// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TelecomManager constructor's retained Context, separate from its shared service.

use native_application_abi::SharedReference;

/// One Context-cached TelecomManager instance. Its service is still the process-shared
/// TelecomManager service cache; constructing a manager does not query that service.
pub struct TelecomManager {
    _context: SharedReference,
    uses_application_context: bool,
}

impl TelecomManager {
    /// Selects the application Context only when it exists and the attribution tags match.
    ///
    /// The caller supplies its original getApplicationContext result. The tag comparison is
    /// lazy: the original constructor does not call either attribution getter for null app
    /// Context. Both references remain live during that comparison, with the selected one
    /// retained by this instance. The standard Context fetcher passes no service override.
    pub fn new(outer: SharedReference, application: Option<SharedReference>,
        attribution_tags_equal: impl FnOnce() -> bool) -> Self {
        let (selected, uses_application_context) = match application {
            Some(application) if attribution_tags_equal() => (application, true),
            _ => (outer, false),
        };
        Self { _context: selected, uses_application_context }
    }

    /// Constructor selection for the Context cache's lifetime adapter. An outward view needs
    /// to retain the caller only when this instance selected that caller, not its Application.
    pub fn uses_application_context(&self) -> bool {
        self.uses_application_context
    }
}
