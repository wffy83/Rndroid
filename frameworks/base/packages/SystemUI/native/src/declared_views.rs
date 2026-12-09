// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Finite constructors of this SystemUI image, reached by the original
//! LayoutInflater.createView. Class declarations stay in the APP; the shared
//! inflater retains its original lookup/factory order, Context and XML cursor.
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{ConstructorContext, DeclaredViewFactory, ViewClass, ViewResult};
#[cfg(feature = "wallpaper-diagnostic-image")]
use std::sync::Arc;
use crate::collapsed_status_bar_views::{ALPHA_FRAME, CALL_BACKGROUND, CALL_CHRONOMETER, HEADS_UP, USER_SWITCHER};

const STATUS_BAR_WINDOW_VIEW: &str = "com.android.systemui.statusbar.window.StatusBarWindowView";
const ALPHA_LINEAR_LAYOUT: &str = "com.android.keyguard.AlphaOptimizedLinearLayout";
static ALPHA_LINEAR_CLASS: ViewClass<()> = ViewClass::new();
#[cfg(target_os = "android")]
pub(super) static PIN_MESSAGE_CLASS: ViewClass<()> = ViewClass::new();


const DECLARATIONS: &[&str] = &[
    STATUS_BAR_WINDOW_VIEW,
    crate::notification_shade_window_view::NAME,
    crate::notification_panel_view::NAME,
    crate::keyguard_status_view::CLOCK,
    crate::scrim_view::NAME,
    crate::back_drop_view::NAME,
    crate::light_reveal_scrim::NAME,
    crate::auth_keyguard_message_area::NAME,
    crate::nearest_touch_frame::NAME,
    crate::navigation_handle::NAME,
    crate::navigation_bar_inflater_view::NAME,
    crate::navigation_bar_view::NAME,
    crate::navigation_bar_view::FRAME_NAME,
    crate::key_button_view::NAME,
    crate::reverse_linear_layout::NAME,
    crate::status_icon_container::NAME,
    #[cfg(target_os = "android")]
    crate::keyguard_pin_view::NAME,
    #[cfg(target_os = "android")]
    crate::keyguard_pin_view::PASSWORD_ENTRY,
    #[cfg(target_os = "android")]
    crate::keyguard_pin_view::MESSAGE_AREA,
    #[cfg(target_os = "android")]
    crate::keyguard_pin_layout::CONSTRAINT_LAYOUT,
    #[cfg(target_os = "android")]
    crate::keyguard_pin_layout::GUIDELINE,
    #[cfg(target_os = "android")]
    crate::keyguard_pin_layout::FLOW,
    #[cfg(target_os = "android")]
    crate::keyguard_pin_layout::ENTRY_ROW,
    #[cfg(target_os = "android")]
    crate::keyguard_pin_layout::DIGIT,
    #[cfg(target_os = "android")]
    crate::keyguard_pin_layout::BUTTON,
    #[cfg(target_os = "android")]
    crate::keyguard_pin_layout::MESSAGE_VIEW,
    #[cfg(target_os = "android")]
    crate::keyguard_primary_bouncer::SECURITY_CONTAINER,
    #[cfg(target_os = "android")]
    crate::keyguard_primary_bouncer::SECURITY_FLIPPER,
    ALPHA_LINEAR_LAYOUT,
    HEADS_UP,
    ALPHA_FRAME,
    CALL_BACKGROUND,
    CALL_CHRONOMETER,
    USER_SWITCHER,
    #[cfg(feature = "wallpaper-diagnostic-image")]
    crate::phone_status_bar_view::NAME,
    #[cfg(feature = "wallpaper-diagnostic-image")]
    crate::status_bar_clock::NAME,
    #[cfg(feature = "wallpaper-diagnostic-image")]
    crate::battery_meter_view::NAME,
];

pub(super) struct SystemUiViewFactory;

impl DeclaredViewFactory for SystemUiViewFactory {
    fn construct(
        name: &[u16],
        context: Option<&ConstructorContext>,
        attributes: Option<&XmlParserSdkView>,
    ) -> Result<Option<ViewResult>, CallbackFailure> {
        let Some(class) = DECLARATIONS.iter().copied().find(|class| name.iter().copied().eq(class.encode_utf16())) else {
            return Ok(None);
        };
        let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let attributes = attributes.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        #[cfg(target_os = "android")]
        if matches!(class, crate::keyguard_pin_layout::CONSTRAINT_LAYOUT | crate::keyguard_pin_layout::GUIDELINE
            | crate::keyguard_pin_layout::FLOW | crate::keyguard_pin_layout::DIGIT | crate::keyguard_pin_layout::BUTTON)
            && !crate::keyguard_pin_layout::accepts_layout(class, attributes)? {
            return Ok(None);
        }
        let view = match class {
            crate::nearest_touch_frame::NAME => crate::nearest_touch_frame::construct(context, attributes)?,
            crate::navigation_handle::NAME => crate::navigation_handle::construct(context, attributes)?,
            crate::navigation_bar_inflater_view::NAME =>
                crate::navigation_bar_inflater_view::construct(context, attributes)?,
            crate::navigation_bar_view::NAME =>
                crate::navigation_bar_view::construct(context, attributes)?,
            crate::navigation_bar_view::FRAME_NAME =>
                crate::navigation_bar_view::construct_frame(context, attributes)?,
            crate::key_button_view::NAME =>
                crate::navigation_bar_inflater_view::construct_button(context, attributes)?,
            crate::reverse_linear_layout::NAME => crate::reverse_linear_layout::construct(context, attributes)?,
            crate::scrim_view::NAME => crate::scrim_view::construct(context, attributes)?,
            crate::back_drop_view::NAME => crate::back_drop_view::construct(context, attributes)?,
            crate::light_reveal_scrim::NAME => crate::light_reveal_scrim::construct(context, attributes)?,
            crate::auth_keyguard_message_area::NAME =>
                crate::auth_keyguard_message_area::construct(context, attributes)?,
            crate::notification_shade_window_view::NAME =>
                crate::notification_shade_window_view::construct(context, attributes)?,
            crate::notification_panel_view::NAME =>
                crate::notification_panel_view::construct(context, attributes)?,
            crate::keyguard_status_view::CLOCK =>
                crate::keyguard_status_view::construct_clock(context, attributes, name)?,
            #[cfg(target_os = "android")]
            crate::keyguard_pin_view::NAME => crate::keyguard_pin_view::construct(context, attributes)?,
            #[cfg(target_os = "android")]
            crate::keyguard_pin_view::PASSWORD_ENTRY => crate::keyguard_pin_view::construct_entry(context, attributes)?,
            #[cfg(target_os = "android")]
            crate::keyguard_pin_view::MESSAGE_AREA => {
                let declaration = PIN_MESSAGE_CLASS.declare_inherited((), class);
                native_text_view_client::TextView::new_styled_subclass(context, Some(attributes), 0x01010084, name, declaration)?
            }
            #[cfg(target_os = "android")]
            crate::keyguard_pin_layout::CONSTRAINT_LAYOUT | crate::keyguard_pin_layout::GUIDELINE
            | crate::keyguard_pin_layout::FLOW | crate::keyguard_pin_layout::ENTRY_ROW
            | crate::keyguard_pin_layout::DIGIT | crate::keyguard_pin_layout::BUTTON
            | crate::keyguard_pin_layout::MESSAGE_VIEW =>
                crate::keyguard_pin_layout::construct(class, name, context, attributes)?,
            #[cfg(target_os = "android")]
            crate::keyguard_primary_bouncer::SECURITY_CONTAINER | crate::keyguard_primary_bouncer::SECURITY_FLIPPER =>
                crate::keyguard_primary_bouncer::construct(class, context, attributes, name)?,
            STATUS_BAR_WINDOW_VIEW =>
                crate::status_bar_window_view::StatusBarWindowView::construct(context, Some(attributes))?,
            crate::status_icon_container::NAME =>
                crate::status_icon_container::StatusIconContainer::construct(context, Some(attributes))?,
            ALPHA_LINEAR_LAYOUT => {
                let declaration = ALPHA_LINEAR_CLASS.declare_inherited((), class).with_overlapping_rendering(false);
                native_linear_layout_client::LinearLayout::new_subclass(context, Some(attributes), name, declaration)?
            }
            HEADS_UP | ALPHA_FRAME | CALL_BACKGROUND | CALL_CHRONOMETER | USER_SWITCHER =>
                crate::collapsed_status_bar_views::construct(class, name, context, attributes)?,
            #[cfg(feature = "wallpaper-diagnostic-image")]
            crate::phone_status_bar_view::NAME =>
                crate::phone_status_bar_view::PhoneStatusBarView::construct(context, attributes,
                    status_bar_view_bindings)?,
            #[cfg(feature = "wallpaper-diagnostic-image")]
            crate::status_bar_clock::NAME =>
                crate::status_bar_clock::Clock::construct(context, Some(attributes),
                    || status_bar_component()?.clock_bindings())?,
            #[cfg(feature = "wallpaper-diagnostic-image")]
            crate::battery_meter_view::NAME =>
                crate::battery_meter_view::BatteryMeterView::construct(context, Some(attributes),
                    || Ok(Arc::downgrade(&status_bar_component()?)))?,
            _ => unreachable!("all SystemUI declarations have a constructor"),
        };
        Ok(Some(view))
    }
}

#[cfg(feature = "wallpaper-diagnostic-image")]
fn status_bar_component() -> Result<Arc<crate::reference_component_providers::ReferenceSysUIProviders>, CallbackFailure> {
    match crate::status_bar_initializer::inflating_component()? {
        Some(component) => Ok(component),
        None => crate::wallpaper_image::dependency_component(),
    }
}

#[cfg(feature = "wallpaper-diagnostic-image")]
fn status_bar_view_bindings() -> Result<crate::phone_status_bar_view::Bindings, CallbackFailure> {
    if let Some(component) = crate::status_bar_initializer::inflating_component()? {
        return Ok(crate::phone_status_bar_view::Bindings {
            insets: component.status_bar_content_insets_provider()?,
            component: Arc::downgrade(&component),
        });
    }
    crate::wallpaper_image::status_bar_view_bindings()
}
