// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original iconloader_base IconProvider class and constructor. This crate is
//! carried by the original consuming APP artifact, as the Java static library was.
//! Android ComponentName parsing and System Resources remain in Framework.
use native_application_client::InwardApplicationContext;
use native_component_name_sdk::ComponentName;
use native_context_sdk::{Context, Error as ContextError};
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use native_task_organizer_sdk::ActivityInfo;
use std::sync::Arc;
mod resources {
    include!(concat!(env!("OUT_DIR"), "/icon_provider_resource_ids.rs"));
}

/// Original declaring-class fields, once per actual APP class cohort.
pub struct IconProviderClass {
    _config_icon_mask_res_id: u32,
    _at_least_t: bool,
}
impl IconProviderClass {
    /// Original CONFIG_ICON_MASK_RES_ID initializer precedes ATLEAST_T.
    /// The owner of this class cohort supplies the one shared class instance.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        let id = native_context_sdk::Resources::system()
            .named_identifier("config_icon_mask", "string", "android")
            .map_err(|original| original.into_callback_failure())?;
        let sdk = native_build_version::sdk_int()?;
        // BuildCompat.isAtLeastT short-circuits on the original SDK_INT field.
        // This Android 14 build uses that exact first branch, without codename I/O.
        let at_least_t = if sdk >= 33 {
            true
        } else {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "NativeBoundary: IconProvider pre-T BuildCompat codename branch is unpaired",
            )));
        };
        Ok(Arc::new(Self {
            _config_icon_mask_res_id: id,
            _at_least_t: at_least_t,
        }))
    }
}

enum ProviderContext {
    Inward(InwardApplicationContext),
    Direct(Context),
}
impl ProviderContext {
    fn with_context<R>(&self, body: impl FnOnce(&Context) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        match self {
            Self::Inward(context) => {
                let rooted = context.rooted()?;
                let sdk = Context::from_borrowed(rooted.as_abi());
                body(&sdk)
            }
            Self::Direct(context) => body(context),
        }
    }
}

/// The original IconProvider allocation, retaining its same Context and parsed components.
pub struct IconProvider {
    context: ProviderContext,
    calendar: Option<ComponentName>,
    clock: Option<ComponentName>,
    class: Arc<IconProviderClass>,
}
impl IconProvider {
    /// Original Context assignment, then calendar parse, then clock parse.
    /// Constructor performs no icon load or receiver registration.
    pub fn new(
        context: InwardApplicationContext,
        class: Arc<IconProviderClass>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let parent = context.rooted()?;
        let sdk = Context::from_borrowed(parent.as_abi());
        let calendar = component(&sdk, resources::CALENDAR_COMPONENT_NAME)?;
        let clock = component(&sdk, resources::CLOCK_COMPONENT_NAME)?;
        Ok(Arc::new(Self {
            context: ProviderContext::Inward(context),
            calendar,
            clock,
            class,
        }))
    }

    /// Same IconProvider(Context) constructor for a standalone derived Context (e.g. HighResIconProvider).
    pub fn new_for_context(
        context: Context,
        class: Arc<IconProviderClass>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let calendar = component(&context, resources::CALENDAR_COMPONENT_NAME)?;
        let clock = component(&context, resources::CLOCK_COMPONENT_NAME)?;
        Ok(Arc::new(Self {
            context: ProviderContext::Direct(context),
            calendar,
            clock,
            class,
        }))
    }

    /// Same declaring-class cohort shared by this provider.
    pub fn class(&self) -> Arc<IconProviderClass> {
        self.class.clone()
    }

    /// Original IconProvider.getIcon(ActivityInfo, int iconDpi).
    pub fn get_icon(&self, info: &ActivityInfo, icon_dpi: i32) -> Result<Option<Drawable>, CallbackFailure> {
        let (package_utf16, fields) = info.fields()?;
        if let Some(calendar) = &self.calendar {
            if calendar.package_name()? == package_utf16 {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "NativeBoundary: IconProvider.loadCalendarDrawable is not paired",
                )));
            }
        } else if let Some(clock) = &self.clock {
            if clock.package_name()? == package_utf16 {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "NativeBoundary: IconProvider ClockDrawableWrapper is not paired",
                )));
            }
        }
        self.load_activity_info_icon(info, &package_utf16, fields.icon_resource, icon_dpi)
    }

    fn load_activity_info_icon(
        &self,
        info: &ActivityInfo,
        package_utf16: &[u16],
        icon_res: i32,
        density: i32,
    ) -> Result<Option<Drawable>, CallbackFailure> {
        let app_info = info.application_info()?;
        self.context.with_context(|context| {
            let pm = context
                .package_manager()
                .map_err(ContextError::into_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut icon: Option<Drawable> = None;
            if density != 0 && icon_res != 0 {
                match pm.resources_for_application_info(&app_info) {
                    Ok(res) => match res.drawable_for_density(icon_res as u32, density, None) {
                        Ok(drawable) => icon = drawable,
                        Err(err)
                            if native_throwable_sdk::has_catch_membership(
                                &err,
                                native_throwable_sdk::CatchMembership::ResourcesNotFound,
                            ) => {}
                        Err(err) => return Err(err),
                    },
                    Err(ContextError::NameNotFound(_)) => {}
                    Err(err) => {
                        let failure = err.into_callback_failure();
                        if !native_throwable_sdk::has_catch_membership(
                            &failure,
                            native_throwable_sdk::CatchMembership::NameNotFound,
                        ) && !native_throwable_sdk::has_catch_membership(
                            &failure,
                            native_throwable_sdk::CatchMembership::ResourcesNotFound,
                        ) {
                            return Err(failure);
                        }
                    }
                }
            }
            if icon.is_none() {
                icon = pm.load_activity_icon(&app_info, package_utf16, icon_res)?;
            }
            Ok(icon)
        })
    }
}
fn component(context: &Context, id: u32) -> Result<Option<ComponentName>, CallbackFailure> {
    let resources = context
        .context_resources()
        .map_err(|original| original.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let text = resources
        .text(id)
        .map_err(|original| original.into_callback_failure())?;
    if text.is_empty() {
        Ok(None)
    } else {
        ComponentName::unflatten(Some(&text))
    }
}

/// Original superclass constructor around the actual shared Canvas/PackageManager.
pub mod base_icon_factory;
/// Original BubbleIconFactory constructor cohort in the same APP static library.
pub mod bubble_icon_factory;
/// Original empty color-extraction fields; pixel scanning is not invoked here.
pub mod color_extractor;
