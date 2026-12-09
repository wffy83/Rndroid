// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! StatusBarIconController's original icon_blacklist tunable.

use crate::{
    status_bar_content_insets_provider::ids::STATUS_BAR_ICONS_TO_EXCLUDE,
    status_bar_icon_controller::StatusBarIconControllerImpl,
    tuner_service::{TunableRegistration, TunerService},
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::{collections::BTreeSet, sync::Arc};

pub(crate) fn bind(
    icons: &Arc<StatusBarIconControllerImpl>,
    context: InwardApplicationContext,
    service: &Arc<TunerService>,
) -> Result<TunableRegistration, CallbackFailure> {
    let icons = Arc::downgrade(icons);
    service.add_tunable("icon_blacklist", Arc::new(move |value| {
        let Some(icons) = icons.upgrade() else { return Ok(()) };
        icons.set_icon_hide_list(icon_hide_list(value, || {
            let source = context.rooted()?;
            Context::from_borrowed(source.as_abi()).context_resources()
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)
        })?)
    }))
}

pub(crate) fn icon_hide_list(value: Option<&str>,
    resources: impl FnOnce() -> Result<native_system_resources_client::Resources, CallbackFailure>)
    -> Result<BTreeSet<Vec<u16>>, CallbackFailure> {
    let names: Vec<Option<String>> = match value {
        Some(value) => value.split(',').map(|name| Some(name.to_owned())).collect(),
        None => resources()?.string_array_classified(STATUS_BAR_ICONS_TO_EXCLUDE)
            .map_err(|error| error.into_callback_failure())?,
    };
    Ok(names.into_iter().flatten().filter(|name| !name.is_empty())
        .map(|name| name.encode_utf16().collect()).collect())
}
