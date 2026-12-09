// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IAppWidgetService operations reached by the constructor task.
//! The paired local/Binder producer is AppWidgetServiceImpl, never this Framework class.
use crate::native_appwidget_manager_client::provider_info::ProviderList;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::Utf16ComponentName;

/// Actual service failure and the original AIDL producer's checked catch membership.
pub struct CallFailure {
    /// Same original failure/cause, not a reconstructed status message.
    pub original: CallbackFailure,
    /// Checked RemoteException, declared at the actual local/transport throw site.
    pub remote_exception: bool,
}

/// Same IAppWidgetService allocation/proxy captured by the original constructor.
pub trait AppWidgetService: Send + Sync {
    /// Original category/profile/package query, before client dimension conversion.
    fn installed_providers_for_profile(&self, category: i32, profile: i32,
        package: Option<&[u16]>) -> Result<ProviderList, CallFailure>;
    /// Original nullable ComponentName[]; empty is not omitted and still triggers saving.
    fn notify_provider_inheritance(&self, components: Option<&[Option<Utf16ComponentName>]>)
        -> Result<(), CallFailure>;
}
