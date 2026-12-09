// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SmartSuggestionsHelper's reached constructor and retained state. Constructing this object
//! does not bind or run a TextClassifier; those operations belong to its later notification path.

use native_handler_runtime::CallbackFailure;
use native_service_context_client::{ServiceContext, TextClassificationManager};
use native_status_bar_notification_sdk::StatusBarNotification;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

const MAX_RESULT_ID_TO_CACHE: usize = 20;

/// Original SmartSuggestionsConfig supplied by the same AssistantSettings instance.
pub trait SmartSuggestionsConfig: Send + Sync {
    /// Whether the current live config permits contextual text replies.
    fn should_generate_replies(&self) -> bool;
    /// Whether the current live config permits contextual actions.
    fn should_generate_actions(&self) -> bool;
    /// Maximum suggestions retained for one notification result.
    fn max_suggestions(&self) -> i32;
    /// Maximum conversation messages extracted before classification.
    fn max_messages_to_extract(&self) -> i32;
}

/// One later TextClassifier logging session. Its concrete owner is not constructed merely by
/// SmartSuggestionsHelper.new; insertion and eviction are reached after classification returns.
pub trait SmartSuggestionsLogSession: Send {
    /// Releases the original TextClassifier session when the LRU removes the entry.
    fn destroy(self: Box<Self>);
}

struct SessionEntry {
    key: Vec<u16>,
    session: Box<dyn SmartSuggestionsLogSession>,
}

struct SessionCache {
    entries: VecDeque<SessionEntry>,
}

impl SessionCache {
    fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    fn remove(&mut self, key: &[u16]) {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.key.as_slice() == key)
        {
            if let Some(entry) = self.entries.remove(index) {
                entry.session.destroy();
            }
        }
    }

    fn put(&mut self, key: Vec<u16>, session: Box<dyn SmartSuggestionsLogSession>) {
        self.remove(&key);
        if self.entries.len() == MAX_RESULT_ID_TO_CACHE {
            if let Some(entry) = self.entries.pop_front() {
                entry.session.destroy();
            }
        }
        self.entries.push_back(SessionEntry { key, session });
    }
}

/// Original constructor fields: the same Service Context, that Context's cached manager,
/// the AssistantSettings object, and a new empty 20-entry result-id LRU.
pub struct SmartSuggestionsHelper {
    context: ServiceContext,
    text_classification_manager: Option<TextClassificationManager>,
    config: Arc<dyn SmartSuggestionsConfig>,
    session_cache: Mutex<SessionCache>,
}

/// A non-system notification may enter the classification branch; its actual messaging/action
/// producers have not reached this PRE_BOOT path and must not be reported as empty suggestions.
#[derive(Debug)]
pub struct UnpairedConversationEligibility;
impl std::fmt::Display for UnpairedConversationEligibility {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("non-system conversation suggestion eligibility is not paired")
    }
}
impl std::error::Error for UnpairedConversationEligibility {}

impl SmartSuggestionsHelper {
    /// Original same-Service-Context constructor and cached manager query.
    pub fn new(
        context: ServiceContext,
        config: Arc<dyn SmartSuggestionsConfig>,
    ) -> Result<Self, CallbackFailure> {
        // getSystemService(TextClassificationManager.class) is a CachedServiceFetcher query here.
        // It constructs no TextClassifier session and makes no classification Binder call.
        let text_classification_manager = context.text_classification_manager()?;
        Ok(Self {
            context,
            text_classification_manager,
            config,
            session_cache: Mutex::new(SessionCache::new()),
        })
    }

    /// Retains the exact Service Context passed to the original constructor.
    pub fn context(&self) -> &ServiceContext {
        &self.context
    }

    /// Nullable result from that Context's real cached manager lookup.
    pub fn text_classification_manager(&self) -> Option<&TextClassificationManager> {
        self.text_classification_manager.as_ref()
    }

    /// The same mutable AssistantSettings object, not a snapshot of its four flags.
    pub fn config(&self) -> &dyn SmartSuggestionsConfig {
        self.config.as_ref()
    }

    /// Number of actually retained result sessions. The constructor begins at zero.
    pub fn retained_result_count(&self) -> usize {
        self.session_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .len()
    }

    /// Original LruCache.remove/put lifecycle when a later classification producer supplies a
    /// concrete session. Every replaced or evicted session receives `destroy` exactly once.
    pub fn retain_result_session(
        &self,
        key: Vec<u16>,
        session: Box<dyn SmartSuggestionsLogSession>,
    ) {
        self.session_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .put(key, session);
    }

    /// The next notification for the same key removes and destroys its prior logging session
    /// before any eligibility/classification checks.
    pub fn forget_result_session(&self, key: &[u16]) {
        self.session_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(key);
    }

    /// Original onNotificationEnqueued's reached system-notification branch. Removal of the
    /// prior logging session precedes the two live DeviceConfig reads. For the platform package
    /// both eligibility predicates short-circuit before TextClassifier construction and the
    /// actual result has zero actions/replies; callers must still create and send its nonnull
    /// empty-signals Adjustment. A potentially eligible non-system value is explicit P1.
    pub fn on_notification_enqueued_system_branch(
        &self,
        sbn: &StatusBarNotification,
        process_user: i32,
    ) -> Result<(), UnpairedConversationEligibility> {
        self.forget_result_session(&sbn.key());
        const INELIGIBLE_ACTION_FLAGS: i32 = 0x2 | 0x40 | 0x200 | 0x20;
        if self.config.should_generate_replies()
            && sbn.user_id() == process_user
            && !sbn.package_name().is_empty()
            && sbn.package_name() != "android"
        {
            return Err(UnpairedConversationEligibility);
        }
        if self.config.should_generate_actions()
            && sbn.user_id() == process_user
            && sbn.notification().flags() & INELIGIBLE_ACTION_FLAGS == 0
            && !sbn.package_name().is_empty()
            && sbn.package_name() != "android"
        {
            return Err(UnpairedConversationEligibility);
        }
        Ok(())
    }
}
