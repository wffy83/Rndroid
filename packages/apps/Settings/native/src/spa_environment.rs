// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached `SpaEnvironmentFactory.reset(new SettingsSpaEnvironment(this))` state.
//!
//! Compose pages, repositories and slices are Kotlin `lazy` properties and are not touched
//! by SettingsApplication.onCreate. This is the one APP-image static, not a new Framework or
//! cross-process registry. A later real SPA consumer must extend the same owner in place.

use native_application_client::{Application, ApplicationContext};
use std::sync::Mutex;

const TAG: &str = "SpaEnvironment";

struct SettingsSpaEnvironment {
    // SpaEnvironment.appContext evaluates context.applicationContext in its base constructor,
    // before SettingsSpaEnvironment.logger reads the FeatureFlagUtils value. A null result
    // falls back to the original constructor argument; the published Context is not replaced
    // by that argument when it exists.
    _app_context: SpaAppContext,
    // SettingsSpaEnvironment.logger chooses SpaLogProvider only when the eager flag is true.
    _metrics_logger_enabled: bool,
}

enum SpaAppContext {
    Published { _context: ApplicationContext },
    Original { _context: Application },
}

static ENVIRONMENT: Mutex<Option<SettingsSpaEnvironment>> = Mutex::new(None);

/// Completes the eager constructor and factory reset reached by SettingsApplication.onCreate.
/// The caller must have evaluated the base SpaEnvironment.applicationContext before reading
/// FeatureFlagUtils.SETTINGS_ENABLE_SPA_METRICS, then pass that exact nullable result here.
pub fn reset(
    context: &Application,
    constructor_application_context: Option<ApplicationContext>,
    metrics_logger_enabled: bool,
) {
    let environment = SettingsSpaEnvironment {
        _app_context: constructor_application_context
            .map(|context| SpaAppContext::Published { _context: context })
            .unwrap_or_else(|| SpaAppContext::Original {
                _context: context.clone(),
            }),
        _metrics_logger_enabled: metrics_logger_enabled,
    };
    *ENVIRONMENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(environment);
    native_log_output::debug(native_log_output::MAIN, TAG, "reset");
}
