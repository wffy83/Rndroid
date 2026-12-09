// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! `com.android.internal.util.NotificationMessagingUtil` for the reached notification paths.
//! Each instance owns its own per-user SMS cache and retained main-Looper ContentObserver.

use binder::{ExceptionCode, Status};
use crate::native_content_runtime::{
    allocate_content_observer_id, ContentError, ContentObserverChange,
    ContentObserverServiceEndpoint, ContentObserverTransport, NativeContentObserverTransport,
};
use crate::native_content_settings_client::NativeMessagingSettingsObserverClient;
use crate::native_context_impl::NativeApplicationContext;
use native_handler_runtime::{CallbackFailure, HandlerExecutor, Looper};
use crate::native_status_bar_notification::StatusBarNotification;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const USER_ALL: i32 = -1;
const USER_NULL: i32 = -10_000;

/// Keeps the original producer category or identifies an unpaired Native Context readout.
#[derive(Debug)]
pub enum MessagingError {
    /// Main-Looper Handler construction or another original Framework exception.
    Callback(CallbackFailure),
    /// The retained ContentService Binder operation failed.
    Binder(Status),
    /// The Content resolver, URI or observer operation failed.
    Content(ContentError),
    /// Existing Context projection has only a String diagnostic, not a Throwable lease.
    ContextOpaque(String),
    /// An external Notification style payload has no original classification yet.
    UnknownStyle,
}
impl std::fmt::Display for MessagingError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Callback(error) => write!(out, "NotificationMessagingUtil callback: {error}"),
            Self::Binder(error) => write!(out, "NotificationMessagingUtil Binder: {error}"),
            Self::Content(error) => write!(out, "NotificationMessagingUtil Content: {error}"),
            Self::ContextOpaque(error) => {
                write!(
                    out,
                    "NotificationMessagingUtil Context readout unavailable: {error}"
                )
            }
            Self::UnknownStyle => write!(out, "Notification MessagingStyle producer unavailable"),
        }
    }
}
impl std::error::Error for MessagingError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Callback(error) => Some(error),
            Self::Binder(error) => Some(error),
            Self::Content(error) => Some(error),
            Self::ContextOpaque(_) | Self::UnknownStyle => None,
        }
    }
}

impl MessagingError {
    /// Preserve the original producer lease on the NMS callback path. An existing Context
    /// String projection or unknown style remains an explicit Native diagnostic, never a
    /// reconstructed Android Throwable/class/stack.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Callback(failure) => failure,
            Self::Binder(status) => {
                native_binder_death::failure::status_to_callback_failure(status)
            }
            Self::Content(error) => error.into_callback_failure(),
            error @ (Self::ContextOpaque(_) | Self::UnknownStyle) => CallbackFailure::new(error),
        }
    }
}

/// Same-instance Framework utility, not a cache copied into ZenModeFiltering or NMS.
pub struct NotificationMessagingUtil {
    _context: NativeApplicationContext,
    settings: NativeMessagingSettingsObserverClient,
    default_sms_app: Arc<Mutex<BTreeMap<i32, Option<String>>>>,
    _observer: Arc<NativeContentObserverTransport>,
    _service: Arc<dyn ContentObserverServiceEndpoint>,
}

impl NotificationMessagingUtil {
    /// Field initialization builds the observer on the main Looper before the constructor
    /// registers its one Secure URI on this Context's resolver. Registration's internal bool
    /// is ignored like the original void API; no Settings read occurs until a cache miss or
    /// matching onChange. There is no automatic unregister in the original utility.
    pub fn new(
        context: NativeApplicationContext,
        settings: NativeMessagingSettingsObserverClient,
    ) -> Result<Arc<Self>, MessagingError> {
        let main_handler = Looper::main_handler().ok_or_else(|| {
            MessagingError::Callback(native_binder_death::failure::status_to_callback_failure(
                Status::new_exception_str(
                    ExceptionCode::NULL_POINTER,
                    Some("looper must not be null"),
                ),
            ))
        })?;
        let uri = settings
            .sms_default_application_uri()
            .map_err(MessagingError::Content)?;
        let cache = Arc::new(Mutex::new(BTreeMap::new()));
        let callback_cache = cache.clone();
        let callback_settings = settings.clone();
        let callback_uri = uri;
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(),
            HandlerExecutor::new(&main_handler),
            Arc::new(move |change: ContentObserverChange| {
                if change
                    .uris
                    .iter()
                    .any(|candidate| candidate == &callback_uri)
                {
                    let value =
                        callback_settings.sms_default_application_for_user(change.user_id)?;
                    callback_cache
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .insert(change.user_id, value);
                }
                Ok(())
            }),
        )
        .map_err(MessagingError::Content)?;
        let resolver = context
            .content_resolver()
            .map_err(MessagingError::ContextOpaque)?;
        let service =
            crate::native_content_adapter::framework_content_service().map_err(MessagingError::Binder)?;
        let user_id = i32::try_from(context.user_id()).map_err(|_| {
            MessagingError::ContextOpaque("Context user ID exceeds Android signed range".to_owned())
        })?;
        let target_sdk = context
            .application_target_sdk()
            .map_err(MessagingError::ContextOpaque)?;
        let transport: Arc<dyn ContentObserverTransport> = observer.clone();
        let _registered = settings
            .register(&resolver, &service, transport, user_id, target_sdk)
            .map_err(MessagingError::Content)?;
        Ok(Arc::new(Self {
            _context: context,
            settings,
            default_sms_app: cache,
            _observer: observer,
            _service: service,
        }))
    }

    /// Original OR order: MessagingStyle, default SMS package, then CATEGORY_MESSAGE. A null
    /// cached package remains a cache miss on the next call, as SparseArray.get returns null.
    pub fn is_messaging(&self, sbn: &StatusBarNotification) -> Result<bool, MessagingError> {
        let fields = sbn.notification.snapshot();
        if !fields.style_complete {
            return Err(MessagingError::UnknownStyle);
        }
        if fields.messaging_style {
            return Ok(true);
        }
        if self.is_default_messaging_app(sbn)? {
            return Ok(true);
        }
        Ok(fields.category.as_deref() == Some("msg"))
    }

    /// Original ranking predicate with its own category and default-app ordering.
    pub fn is_important_messaging(&self, sbn: &StatusBarNotification, importance: i32)
        -> Result<bool, MessagingError> {
        if importance < 2 { return Ok(false); }
        let fields = sbn.notification.snapshot();
        if !fields.style_complete { return Err(MessagingError::UnknownStyle); }
        Ok(fields.messaging_style || (fields.category.as_deref() == Some("msg")
            && self.is_default_messaging_app(sbn)?))
    }

    fn is_default_messaging_app(
        &self,
        sbn: &StatusBarNotification,
    ) -> Result<bool, MessagingError> {
        if matches!(sbn.user_id, USER_ALL | USER_NULL) {
            return Ok(false);
        }
        let cached = self
            .default_sms_app
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&sbn.user_id)
            .cloned()
            .flatten();
        let package = if let Some(package) = cached {
            Some(package)
        } else {
            let package = self
                .settings
                .sms_default_application_for_user(sbn.user_id)
                .map_err(MessagingError::Callback)?;
            self.default_sms_app
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(sbn.user_id, package.clone());
            package
        };
        Ok(package.as_deref() == Some(sbn.package_name.as_str()))
    }
}
