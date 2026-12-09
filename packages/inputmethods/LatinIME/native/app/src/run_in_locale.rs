// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/utils/RunInLocale.java
// Copyright (C) 2013 The Android Open Source Project

//! Original APP RunInLocale, including its shared monitor and finally restoration.
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use native_system_resources_client::Resources;
use once_cell::sync::OnceCell;

pub(crate) fn run<T>(resources: &Resources, locale: Option<&LocaleValue>,
    job: impl FnOnce(&Resources) -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
    static MONITOR: OnceCell<parking_lot::ReentrantMutex<()>> = OnceCell::new();
    let _monitor = MONITOR.get_or_init(|| parking_lot::ReentrantMutex::new(())).lock();
    let configuration = resources.configuration()?;
    if locale.is_none() || locale == configuration.locale().as_ref() {
        return job(resources);
    }
    let saved = configuration.locale();
    let result = (|| {
        configuration.set_locale(locale);
        resources.update_configuration_with_null_metrics(Some(&configuration))?;
        job(resources)
    })();
    // Original finally covers both the first update and job failures. It resets
    // that same object's public field, then calls the same Resources API. A
    // restore failure replaces the earlier result, exactly as that finally does.
    configuration.set_locale(saved.as_ref());
    resources.update_configuration_with_null_metrics(Some(&configuration))?;
    result
}
