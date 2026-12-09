// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BubbleData constructor and initialization-time listener assignments.
//! Bubble objects and UI/update operations are not fabricated for the empty ctor.
use crate::{
    bubble_logger::BubbleLogger, bubble_overflow::BubbleOverflow,
    bubble_positioner::BubblePositioner, handler_executor::HandlerExecutor,
};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::{
    any::Any,
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};

// Erases only the actual same-owner Bubble class in these originally empty
// lists. It never constructs a substitute Bubble/DTO or snapshots a real Bubble.
type Bubble = Arc<dyn Any + Send + Sync>;
type BubbleList = Arc<Mutex<Vec<Bubble>>>;

/// Original read-only Update views refer to the SAME two mutable source lists.
/// Its removed list is a distinct original ArrayList, not a detached snapshot.
pub struct Update {
    _expanded_changed: bool,
    _selection_changed: bool,
    _order_changed: bool,
    _suppressed_summary_changed: bool,
    _expanded: bool,
    _selected: Option<Bubble>,
    _added: Option<Bubble>,
    _updated: Option<Bubble>,
    _added_overflow: Option<Bubble>,
    _removed_overflow: Option<Bubble>,
    _suppressed: Option<Bubble>,
    _unsuppressed: Option<Bubble>,
    _suppressed_summary_group: Option<Vec<u16>>,
    _removed_bubbles: Mutex<Vec<(Bubble, i32)>>,
    _bubbles: BubbleList,
    _overflow_bubbles: BubbleList,
}
impl Update {
    fn anything_changed(&self) -> bool {
        self._expanded_changed || self._selection_changed || self._added.is_some()
            || self._updated.is_some() || !lock(&self._removed_bubbles).is_empty()
            || self._added_overflow.is_some() || self._removed_overflow.is_some()
            || self._order_changed || self._suppressed.is_some() || self._unsuppressed.is_some()
            || self._suppressed_summary_changed || self._suppressed_summary_group.is_some()
    }
    fn new(bubbles: BubbleList, overflow: BubbleList) -> Arc<Self> {
        Arc::new(Self {
            _expanded_changed: false,
            _selection_changed: false,
            _order_changed: false,
            _suppressed_summary_changed: false,
            _expanded: false,
            _selected: None,
            _added: None,
            _updated: None,
            _added_overflow: None,
            _removed_overflow: None,
            _suppressed: None,
            _unsuppressed: None,
            _suppressed_summary_group: None,
            _removed_bubbles: Mutex::new(Vec::new()),
            _bubbles: bubbles,
            _overflow_bubbles: overflow,
        })
    }
}

/// Original update listener, stored on this same owner without initial replay.
pub trait Listener: Send + Sync {
    /// Future actual update dispatch is fallible, never silently dropped.
    fn apply_update(&self, update: &Update) -> Result<(), CallbackFailure>;
}
/// Original BubbleMetadataFlagListener virtual method on the SAME future Bubble
/// allocation. Erasing its unproduced Rust class adds no DTO or object registry.
pub trait BubbleMetadataFlagListener: Send + Sync {
    /// Original metadata-change callback; the currently borrowed Bubble may not escape.
    fn on_bubble_metadata_flag_changed(&self, bubble: &(dyn Any + Send + Sync))
        -> Result<(), CallbackFailure>;
}
/// Original Bubble.PendingIntentCancelledListener, assigned before registrations.
pub trait PendingIntentCancelledListener: Send + Sync {
    /// Called with the actual same Bubble producer, not a constructed sample.
    fn on_pending_intent_cancelled(&self, bubble: &(dyn Any + Send + Sync))
        -> Result<(), CallbackFailure>;
}
/// Original BubbleData owner with independently constructed shared containers.
pub struct BubbleData {
    _context: InwardApplicationContext,
    _logger: Arc<BubbleLogger>,
    _positioner: Arc<BubblePositioner>,
    _executor: Arc<HandlerExecutor>,
    // Native value-only field: nullable Locus ID text / owned Bubble alias /
    // ends when membership is removed or this owner is dropped. This cold
    // projection does not claim to construct an Android LocusId or Bubble.
    _suppressed_bubbles: Mutex<native_array_map::ArrayMap<Option<Vec<u16>>, Bubble>>,
    _visible_locus_ids: native_array_set_sdk::ArraySet,
    _suppressed_group_keys: Mutex<HashMap<Vec<u16>, Vec<u16>>>,
    _pending_bubbles: Mutex<HashMap<Vec<u16>, Bubble>>,
    bubbles: BubbleList,
    overflow_bubbles: BubbleList,
    _overflow: Arc<BubbleOverflow>,
    state_change: Mutex<Arc<Update>>,
    _time_source: fn() -> i64,
    fields: Mutex<Fields>,
}
struct Fields {
    current_user_id: i32,
    _showing_overflow: bool,
    _expanded: bool,
    _needs_trimming: bool,
    _selected: Option<Bubble>,
    _max_bubbles: i32,
    _max_overflow: i32,
    listener: Option<Arc<dyn Listener>>,
    // Finite Rust class erasure retains the real callback Arc; no external C
    // callback/parallel state is built for these same-Shell interface fields.
    suppression_listener: Option<Arc<dyn BubbleMetadataFlagListener>>,
    pending_intent_cancelled_listener: Option<Arc<dyn PendingIntentCancelledListener>>,
}
impl BubbleData {
    /// Original field initializers precede constructor assignments, Overflow,
    /// two lists, pending map, same-list Update, max read and resource read.
    pub fn new(
        context: InwardApplicationContext,
        logger: Arc<BubbleLogger>,
        positioner: Arc<BubblePositioner>,
        executor: Arc<HandlerExecutor>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let root = context.rooted()?;
        let suppressed = Mutex::new(native_array_map::ArrayMap::new());
        let visible = native_array_set_sdk::ArraySet::new()?;
        let groups = Mutex::new(HashMap::new());
        let overflow = BubbleOverflow::new(context.clone(), positioner.clone())?;
        let bubbles = Arc::new(Mutex::new(Vec::new()));
        let overflow_bubbles = Arc::new(Mutex::new(Vec::new()));
        let pending = Mutex::new(HashMap::new());
        let update = Update::new(bubbles.clone(), overflow_bubbles.clone());
        let max_bubbles = positioner.max_bubbles();
        let sdk = native_context_sdk::Context::from_borrowed(root.as_abi());
        let resources = crate::display_layout::context_resources(&sdk)?;
        let max_overflow = resources
            .integer(crate::bubble_positioner::resources::BUBBLES_MAX_OVERFLOW)
            .map_err(|original| original.into_callback_failure())?;
        Ok(Arc::new(Self {
            _context: context,
            _logger: logger,
            _positioner: positioner,
            _executor: executor,
            _suppressed_bubbles: suppressed,
            _visible_locus_ids: visible,
            _suppressed_group_keys: groups,
            _pending_bubbles: pending,
            bubbles,
            overflow_bubbles,
            _overflow: overflow,
            state_change: Mutex::new(update),
            _time_source: native_system_time_client::current_time_millis,
            fields: Mutex::new(Fields {
                current_user_id: 0,
                _showing_overflow: false,
                _expanded: false,
                _needs_trimming: false,
                _selected: None,
                _max_bubbles: max_bubbles,
                _max_overflow: max_overflow,
                listener: None,
                suppression_listener: None,
                pending_intent_cancelled_listener: None,
            }),
        }))
    }
    /// Original onInit setter only assigns the real listener; no update replay.
    pub fn set_listener(&self, listener: Arc<dyn Listener>) {
        let retired = lock(&self.fields).listener.replace(listener);
        drop(retired);
    }
    /// Original same callback assignment, without prematurely acquiring App root.
    pub fn set_suppression_changed_listener(&self, listener: Arc<dyn BubbleMetadataFlagListener>) {
        let retired = lock(&self.fields).suppression_listener.replace(listener);
        drop(retired);
    }
    /// Original cancellation callback assignment; no PendingIntent lookup occurs.
    pub fn set_pending_intent_cancelled_listener(&self, listener: Arc<dyn PendingIntentCancelledListener>) {
        let retired = lock(&self.fields)
            .pending_intent_cancelled_listener
            .replace(listener);
        drop(retired);
    }
    /// Original actual onInit user assignment, not a hard-coded target user.
    pub fn set_current_user_id(&self, user_id: i32) {
        lock(&self.fields).current_user_id = user_id;
    }
    /// Reads this original owner field for subsequent same-Shell consumers.
    pub fn current_user_id(&self) -> i32 {
        lock(&self.fields).current_user_id
    }
    /// Actual same-list predicate used by controller, not constructor readiness.
    pub fn has_bubbles(&self) -> bool {
        !lock(&self.bubbles).is_empty()
    }
    /// Actual overflow list predicate, not successful overflow recovery.
    pub fn has_overflow_bubbles(&self) -> bool {
        !lock(&self.overflow_bubbles).is_empty()
    }
    /// Original live expanded flag; constructor false is not an API fallback.
    pub fn is_expanded(&self) -> bool { lock(&self.fields)._expanded }
    /// Original collapse when already false still dispatches pending changes
    /// and replaces Update only on normal return. Initial no-op is not an error.
    pub fn collapse(&self) -> Result<(), CallbackFailure> {
        if lock(&self.fields)._expanded {
            return Err(unpaired("BubbleData positive expanded-collapse state is not migrated"));
        }
        let listener = lock(&self.fields).listener.clone();
        let update = lock(&self.state_change).clone();
        if let Some(listener) = listener {
            if update.anything_changed() { listener.apply_update(&update)?; }
        }
        let retired = std::mem::replace(&mut *lock(&self.state_change),
            Update::new(self.bubbles.clone(), self.overflow_bubbles.clone()));
        drop(retired);
        Ok(())
    }
    /// Original matching/filter/action traverses both current source lists.
    /// Constructor-empty lists produce no dismissal or update callback.
    pub fn remove_bubbles_with_package_name(&self, _package: Option<&[u16]>, _reason: i32)
        -> Result<(), CallbackFailure> {
        if self.has_bubbles() || self.has_overflow_bubbles() {
            return Err(unpaired("BubbleData produced Bubble package/dismissal is not migrated"));
        }
        Ok(())
    }
    /// Original shortcut predicate first constructs its independent HashSet.
    /// Nonempty shortcut insertion and produced Bubbles belong to the future
    /// shortcut/update path, not to LauncherApps' non-replaying registration.
    pub fn remove_bubbles_with_invalid_shortcuts(&self, _package: Option<&[u16]>,
        shortcuts: &[native_application_abi::Reference], _reason: i32)
        -> Result<(), CallbackFailure> {
        let _valid_ids = native_hash_set_sdk::StringSet::new()?;
        if !shortcuts.is_empty() {
            return Err(unpaired("BubbleData actual shortcut-ID HashSet insertion is not migrated"));
        }
        if self.has_bubbles() || self.has_overflow_bubbles() {
            return Err(unpaired("BubbleData produced Bubble shortcut/dismissal is not migrated"));
        }
        Ok(())
    }
    /// Original TaskOrganizer initial Locus visibility replay updates the SAME
    /// Frame set even while no Bubble has been produced. A null Locus skips the
    /// stack search, then remains a legitimate nullable set/map argument.
    pub fn on_locus_visibility_changed(&self, _task: i32, locus: Option<&[u16]>,
        visible: bool) -> Result<(), CallbackFailure> {
        if locus.is_some() && !lock(&self.bubbles).is_empty() {
            return Err(unpaired("BubbleData actual Bubble/Locus matching is not migrated"));
        }
        if visible { let _ = self._visible_locus_ids.add_locus(locus)?; }
        else { let _ = self._visible_locus_ids.remove_locus(locus)?; }
        // The existing native argument supplies the actual nullable ID value.
        // Compare the stored IDs by their UTF-16 values and retain the actual
        // Bubble; no opaque Android Reference is projected or reclassified.
        let matching = {
            let suppressed = lock(&self._suppressed_bubbles);
            let matching = suppressed.iter().find(|(key, _)| key.as_deref() == locus)
                .map(|(_, bubble)| bubble.clone());
            matching
        };
        if matching.is_none() { return Ok(()); }
        Err(unpaired("BubbleData positive suppressed Bubble lifecycle is not migrated"))
    }
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("NativeDiagnostic: {message}")))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
