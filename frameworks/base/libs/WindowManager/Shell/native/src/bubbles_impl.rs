// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original final BubbleController.BubblesImpl and its CachedState constructor.
use native_handler_runtime::CallbackFailure;
use std::{collections::{HashMap, HashSet}, sync::{Arc, Mutex}};

type Bubble = Arc<dyn std::any::Any + Send + Sync>;

/// Original selected CachedState fields. The three maps and set are independent
/// objects, not a central Bubble cache or projections of BubbleData's own maps.
pub struct CachedState {
    _stack_expanded: bool,
    _selected_key: Option<Vec<u16>>,
    _suppressed_keys: HashSet<Vec<u16>>,
    _suppressed_group_to_notification: HashMap<Vec<u16>, Vec<u16>>,
    _shortcut_to_bubble: HashMap<Vec<u16>, Bubble>,
    _app_bubble_task_ids: HashMap<Vec<u16>, i32>,
    _tmp_bubbles: Mutex<Vec<Bubble>>,
}
impl CachedState {
    fn new() -> Result<Arc<Self>, CallbackFailure> {
        // Preserve Java field initializer order; no cache update/listener runs.
        let suppressed = HashSet::new();
        let groups = HashMap::new();
        let shortcuts = HashMap::new();
        let tasks = HashMap::new();
        Ok(Arc::new(Self { _stack_expanded: false, _selected_key: None,
            _suppressed_keys: suppressed, _suppressed_group_to_notification: groups,
            _shortcut_to_bubble: shortcuts, _app_bubble_task_ids: tasks,
            _tmp_bubbles: Mutex::new(Vec::new()) }))
    }
}
/// Same original mImpl identity. Future public Bubble operations are omitted,
/// not acknowledged as successful unimplemented method bodies.
pub struct BubblesImpl {
    cached: Arc<CachedState>,
}
impl BubblesImpl {
    /// Original one CachedState field; UserBubbleData's separate shade map is
    /// constructed only by the later user-switch producer, not by this mImpl.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        let cached = CachedState::new()?;
        Ok(Arc::new(Self { cached }))
    }
    /// Original getImplCachedState returns the SAME final cache allocation.
    pub fn cached_state(&self) -> &Arc<CachedState> { &self.cached }
}
