// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original typed View members of this Launcher image. Each value is the SAME
//! constructor/findViewById allocation, not a second widget or a public weak
//! reference. The declaring field owns its member directly.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_view_client::{OwnedView, ScopedViewResult, TypedView, ViewClass, ViewInterfaces, ViewResult};

/// Actual Launcher subclass declaration used when a View first enters a typed field.
pub trait DeclaredClass: Sized + 'static {
    const NAME: &'static str;
    const VIEW_CLASS: &'static ViewClass<Self>;
}

type SetInsets = fn(&ScopedViewResult<'_>, [i32; 4]) -> Result<(), CallbackFailure>;

pub(crate) struct LauncherViewInterfaces {
    pub(crate) set_insets: Option<SetInsets>,
    pub(crate) navigable_widget: bool,
    pub(crate) launcher_app_widget_host: bool,
    pub(crate) folder_icon: bool,
    pub(crate) drag_view: bool,
}

impl LauncherViewInterfaces {
    pub(crate) const INHERITED: Self = Self {
        set_insets: None, navigable_widget: false, launcher_app_widget_host: false,
        folder_icon: false, drag_view: false,
    };
}

pub(crate) static VIEW_INTERFACES: ViewInterfaces<LauncherViewInterfaces> = ViewInterfaces::new();

pub(crate) fn is_navigable_widget(view: &ViewResult) -> Result<bool, CallbackFailure> {
    Ok(VIEW_INTERFACES.get(view).is_some_and(|interfaces| interfaces.navigable_widget))
}

pub(crate) fn is_launcher_app_widget_host(view: &ViewResult) -> Result<bool, CallbackFailure> {
    Ok(VIEW_INTERFACES.get(view).is_some_and(|interfaces| interfaces.launcher_app_widget_host))
}

pub(crate) fn is_folder_icon(view: &ScopedViewResult<'_>) -> Result<bool, CallbackFailure> {
    Ok(VIEW_INTERFACES.get(view).is_some_and(|interfaces| interfaces.folder_icon))
}

pub(crate) fn is_drag_view(view: &ViewResult) -> Result<bool, CallbackFailure> {
    Ok(VIEW_INTERFACES.get(view).is_some_and(|interfaces| interfaces.drag_view))
}

pub(crate) fn is_drop_target(view: &ScopedViewResult<'_>) -> Result<bool, CallbackFailure> {
    Ok(crate::workspace::CLASS.borrow(view)?.is_some()
        || crate::delete_drop_target::CLASS.borrow(view)?.is_some()
        || crate::secondary_drop_target::CLASS.borrow(view)?.is_some())
}

/// Restore the original declaration at an erased constructor, lookup or callback boundary.
pub(crate) fn cast_declared_view<'value, 'source, T: DeclaredClass>(
    result: &'value ScopedViewResult<'source>,
) -> Result<TypedView<'value, 'source, T>, CallbackFailure> {
    T::VIEW_CLASS.borrow(result)?.ok_or_else(declared_class_cast_failure::<T>)
}

pub(crate) fn own_declared_view<T: DeclaredClass>(result: ViewResult)
    -> Result<OwnedView<T>, CallbackFailure> {
    T::VIEW_CLASS.own(result)?.ok_or_else(declared_class_cast_failure::<T>)
}

fn declared_class_cast_failure<T: DeclaredClass>() -> CallbackFailure {
    native_throwable_sdk::class_cast_message(Some(&format!("View cannot be cast to {}", T::NAME).to_utf16_vec()))
}
