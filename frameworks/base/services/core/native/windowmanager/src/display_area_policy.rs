// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayAreaPolicy.DefaultProvider's feature masks and HierarchyBuilder's
//! PendingArea topology. The resulting nodes describe the actual DisplayArea
//! objects to instantiate; no DisplayContent is publishable from this plan alone.

use crate::window_manager::display_area::{
    AreaParent, DisplayAreaFeatureDefinition, DisplayAreaNode, DisplayAreaObject,
    DisplayAreaType, PendingTransactionLease, TaskDisplayArea,
};
use crate::window_manager::display_content::{DisplayContent, ImeContainer};
use crate::window_manager::root_window_container::RootWindowContainer;
use crate::window_manager::wms_instance::WindowManagerService;
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use crate::native_phone_window_manager::PhoneWindowManager;
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use std::{collections::BTreeMap, error::Error, io, sync::Arc};

type AnyError = Box<dyn Error + Send + Sync>;

const APPLICATION_LAYER: usize = 2;
const FEATURE_WINDOWED_MAGNIFICATION: i32 = 4;
const FEATURE_HIDE_DISPLAY_CUTOUT: i32 = 6;
const FEATURE_ONE_HANDED: i32 = 3;
const FEATURE_FULLSCREEN_MAGNIFICATION: i32 = 5;
const FEATURE_IME_PLACEHOLDER: i32 = 7;

struct Feature {
    name: &'static str,
    id: i32,
    layers: Vec<bool>,
    dimmable: bool,
}

impl Feature {
    fn new(name: &'static str, id: i32, policy: &PhoneWindowManager) -> Self {
        Self { name, id, layers: vec![false; policy.max_window_layer() as usize + 1],
            dimmable: false }
    }

    fn layer(policy: &PhoneWindowManager, window_type: i32, internal: bool) -> usize {
        policy.window_layer_from_type(window_type, internal, false) as usize
    }

    fn all(mut self) -> Self { self.layers.fill(true); self }

    fn and(mut self, policy: &PhoneWindowManager, types: &[i32]) -> Self {
        for &window_type in types {
            self.layers[Self::layer(policy, window_type, true)] = true;
        }
        self
    }

    fn except(mut self, policy: &PhoneWindowManager, types: &[i32]) -> Self {
        for &window_type in types {
            self.layers[Self::layer(policy, window_type, true)] = false;
        }
        self
    }

    fn up_to(mut self, policy: &PhoneWindowManager, window_type: i32) -> Self {
        let layer = Self::layer(policy, window_type, false);
        self.layers[..layer].fill(true);
        self.layers[Self::layer(policy, window_type, true)] = true;
        self
    }

    fn build(mut self, policy: &PhoneWindowManager) -> Self {
        // Feature.Builder always reserves the last layer for rounded-corner overlay.
        self.layers[policy.max_window_layer() as usize] = false;
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::window_manager) enum PlannedKind {
    Root,
    Feature(usize),
    Tokens,
    TaskDisplayArea,
    ImeContainer,
    SkippedTaskLeaf,
}

pub(in crate::window_manager) struct PlannedArea {
    pub(in crate::window_manager) kind: PlannedKind,
    pub(in crate::window_manager) parent: Option<usize>,
    pub(in crate::window_manager) children: Vec<usize>,
    pub(in crate::window_manager) min_layer: usize,
    pub(in crate::window_manager) max_layer: usize,
}

/// The exact default hierarchy's pending nodes, ordered by original feature and
/// window-layer traversal. `instantiateChildren` must still sort each sibling list
/// by minLayer and create the corresponding real DisplayArea/Surface identities.
pub(in crate::window_manager) struct DefaultHierarchyPlan {
    pub(in crate::window_manager) nodes: Vec<PlannedArea>,
    pub(in crate::window_manager) area_for_layer: Vec<usize>,
    features: Vec<Feature>,
}

impl DefaultHierarchyPlan {
    fn feature_definitions(&self) -> Vec<DisplayAreaFeatureDefinition> {
        self.features.iter().map(|feature| DisplayAreaFeatureDefinition {
            name: feature.name.to_owned(), id: feature.id,
            layers: feature.layers.clone(), dimmable: feature.dimmable,
        }).collect()
    }

    pub(in crate::window_manager) fn build(policy: &PhoneWindowManager, trusted: bool,
        is_default_display: bool) -> Self {
        let mut features = Vec::new();
        if trusted {
            // DefaultProvider.configureTrustedHierarchyBuilder follows this order.
            let mut windowed = Feature::new("WindowedMagnification",
                FEATURE_WINDOWED_MAGNIFICATION, policy)
                .up_to(policy, 2039).except(policy, &[2039]);
            windowed.dimmable = true;
            features.push(windowed.build(policy));
            if is_default_display {
                features.push(Feature::new("HideDisplayCutout",
                    FEATURE_HIDE_DISPLAY_CUTOUT, policy).all()
                    .except(policy, &[2019, 2024, 2000, 2040]).build(policy));
                features.push(Feature::new("OneHanded", FEATURE_ONE_HANDED, policy).all()
                    .except(policy, &[2019, 2024, 2015]).build(policy));
            }
            features.push(Feature::new("FullscreenMagnification",
                FEATURE_FULLSCREEN_MAGNIFICATION, policy).all()
                .except(policy, &[2039, 2011, 2012, 2027, 2019, 2024]).build(policy));
            features.push(Feature::new("ImePlaceholder", FEATURE_IME_PLACEHOLDER, policy)
                .and(policy, &[2011, 2012]).build(policy));
        }

        let layer_count = policy.max_window_layer() as usize + 1;
        let mut plan = Self {
            nodes: vec![PlannedArea { kind: PlannedKind::Root, parent: None,
                children: Vec::new(), min_layer: 0, max_layer: 0 }],
            area_for_layer: vec![0; layer_count], features,
        };
        for feature_index in 0..plan.features.len() {
            let mut current_feature_area: Option<usize> = None;
            for layer in 0..layer_count {
                if !plan.features[feature_index].layers[layer] {
                    current_feature_area = None;
                    continue;
                }
                let parent = plan.area_for_layer[layer];
                if current_feature_area.map_or(true, |index| plan.nodes[index].parent != Some(parent)) {
                    current_feature_area = Some(plan.add(PlannedKind::Feature(feature_index),
                        layer, parent));
                }
                plan.area_for_layer[layer] = current_feature_area.expect("feature node allocated");
            }
        }

        let ime_layer = Feature::layer(policy, 2011, false);
        let ime_dialog_layer = Feature::layer(policy, 2012, false);
        let mut current_leaf: Option<usize> = None;
        let mut previous_kind = PlannedKind::Root;
        for layer in 0..layer_count {
            let kind = if layer == APPLICATION_LAYER { PlannedKind::SkippedTaskLeaf }
                else if layer == ime_layer || layer == ime_dialog_layer {
                    PlannedKind::ImeContainer
                } else { PlannedKind::Tokens };
            let parent = plan.area_for_layer[layer];
            if current_leaf.map_or(true, |index| plan.nodes[index].parent != Some(parent)
                || kind != previous_kind) {
                let leaf = plan.add(kind, layer, parent);
                if kind == PlannedKind::SkippedTaskLeaf {
                    // HierarchyBuilder first adds the skipped Tokens leaf to
                    // this parent, then adds the existing TDA as its sibling.
                    // PendingArea.instantiateChildren skips the Tokens leaf;
                    // putting the TDA beneath it would drop the real area.
                    plan.add(PlannedKind::TaskDisplayArea, APPLICATION_LAYER, parent);
                }
                current_leaf = Some(leaf);
                previous_kind = kind;
            }
            plan.nodes[current_leaf.expect("leaf node allocated")].max_layer = layer;
        }
        plan.compute_max_layer(0);
        plan
    }

    fn add(&mut self, kind: PlannedKind, min_layer: usize, parent: usize) -> usize {
        let index = self.nodes.len();
        self.nodes.push(PlannedArea { kind, parent: Some(parent), children: Vec::new(),
            min_layer, max_layer: min_layer });
        self.nodes[parent].children.push(index);
        index
    }

    fn compute_max_layer(&mut self, index: usize) -> usize {
        let children = self.nodes[index].children.clone();
        for child in children {
            let max = self.compute_max_layer(child);
            self.nodes[index].max_layer = self.nodes[index].max_layer.max(max);
        }
        self.nodes[index].max_layer
    }

    pub(in crate::window_manager) fn feature_name_and_id(&self, index: usize) -> (&'static str, i32, bool) {
        let feature = &self.features[index];
        (feature.name, feature.id, feature.dimmable)
    }

    pub(in crate::window_manager) fn windowed_magnification_at_root(&self) -> Option<usize> {
        let mut matches = self.nodes.iter().enumerate().filter(|(_, node)| {
            matches!(node.kind, PlannedKind::Feature(index)
                if self.features[index].id == FEATURE_WINDOWED_MAGNIFICATION)
        });
        let (index, node) = matches.next()?;
        if matches.next().is_none() && node.parent == Some(0) { Some(index) } else { None }
    }
}

enum AttachedArea {
    Node(Arc<DisplayAreaNode>),
    Task(Arc<TaskDisplayArea>),
    Ime(Arc<ImeContainer>),
}

impl AttachedArea {
    fn object(&self) -> Arc<dyn DisplayAreaObject> {
        match self {
            Self::Node(area) => area.clone(),
            Self::Task(area) => area.clone(),
            Self::Ime(area) => area.clone(),
        }
    }
}

enum ParentArea {
    Root(Arc<DisplayContent>),
    Node(Arc<DisplayAreaNode>),
}

impl ParentArea {
    fn weak_parent(&self) -> AreaParent {
        match self {
            Self::Root(display) => AreaParent::DisplayContent(Arc::downgrade(display)),
            Self::Node(area) => AreaParent::DisplayArea(Arc::downgrade(area)),
        }
    }

    fn surface(&self) -> Result<Arc<SurfaceControl>, String> {
        match self {
            Self::Root(display) => display.policy_surface_control(),
            Self::Node(area) => area.surface_control()
                .ok_or("Parent DisplayArea SurfaceControl is not assigned".into()),
        }
    }

    fn add_child(&self, child: Arc<dyn DisplayAreaObject>) {
        match self {
            Self::Root(display) => { display.add_policy_area_child(child); }
            Self::Node(area) => { area.add_child(child); }
        }
    }

    fn children(&self) -> Vec<Arc<dyn DisplayAreaObject>> {
        match self {
            Self::Root(display) => display.policy_area_child_snapshot(),
            Self::Node(area) => area.child_snapshot(),
        }
    }

    fn check_attached_child_type(&self, child: &Arc<dyn DisplayAreaObject>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let parent_type = match self {
            Self::Root(_) => DisplayAreaType::Any,
            Self::Node(area) => area.area_type()?,
        };
        let children = self.children();
        crate::window_manager::display_area::check_display_area_child_order(parent_type, &children, child)
    }


    fn assign_child_layers(&self, root_pending: &mut Transaction)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let children = self.children();
        match self {
            Self::Root(_) => {
                for (layer, child) in children.iter().enumerate() {
                    if let Some(surface) = child.surface_control() {
                        root_pending.set_layer(&surface, layer as i32)?;
                    }
                }
            }
            Self::Node(node) => {
                let mut lease = PendingTransactionLease::new(node.pending_transaction()?)
                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                for (layer, child) in children.iter().enumerate() {
                    if let Some(surface) = child.surface_control() {
                        lease.transaction().set_layer(&surface, layer as i32)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// The same policy result assigned to DisplayContent.mDisplayAreaPolicy. Its
/// default TDA and feature/leaf lookups all name nodes in the one attached
/// WindowContainer child tree, not mirrored stand-in containers.
pub(in crate::window_manager) struct DefaultDisplayAreaPolicy {
    default_task_display_area: Arc<TaskDisplayArea>,
}

impl DefaultDisplayAreaPolicy {
    /// DefaultProvider.instantiate: allocate the TDA first, then build the
    /// trusted-display features and attach PendingArea children in min-layer
    /// order. Surface creation runs after each parent mChildren insertion,
    /// matching WindowContainer.setParent/onParentChanged.
    pub(in crate::window_manager) fn instantiate(
        service: &Arc<WindowManagerService>,
        display: &Arc<DisplayContent>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        pending: &mut Transaction,
    ) -> Result<Arc<Self>, AnyError> {
        let tda = TaskDisplayArea::new_default(display, service, root, atm);
        let policy_owner = service.policy_for_display_content()?;
        let plan = DefaultHierarchyPlan::build(
            &policy_owner, display.is_trusted()
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?,
            display.display_for_policy()
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?.id() == 0,
        );
        let mut feature_areas = BTreeMap::new();
        let mut area_for_layer = vec![None; plan.area_for_layer.len()];
        let ime = display.ime_container_for_policy();
        Self::attach_children(&plan, 0, ParentArea::Root(Arc::clone(display)),
            service, atm, display, &tda, &ime, pending,
            &mut feature_areas, &mut area_for_layer)?;
        display.on_policy_hierarchy_built(plan.feature_definitions(),
            area_for_layer, feature_areas)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        if !tda.has_parent() {
            return Err(io::Error::new(io::ErrorKind::Other,
                "No display area with FEATURE_DEFAULT_TASK_CONTAINER").into());
        }
        Ok(Arc::new(Self { default_task_display_area: tda }))
    }

    #[allow(clippy::too_many_arguments)]
    fn attach_children(
        plan: &DefaultHierarchyPlan,
        parent_index: usize,
        parent: ParentArea,
        service: &Arc<WindowManagerService>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Arc<DisplayContent>,
        tda: &Arc<TaskDisplayArea>,
        ime: &Arc<ImeContainer>,
        pending: &mut Transaction,
        feature_areas: &mut BTreeMap<i32, Vec<Arc<DisplayAreaNode>>>,
        area_for_layer: &mut [Option<Arc<dyn DisplayAreaObject>>],
    ) -> Result<(), AnyError> {
        let mut children = plan.nodes[parent_index].children.clone();
        native_framework::native_arrays::sort_indices_by(&mut children, &mut |left, right| {
            plan.nodes[left].min_layer.cmp(&plan.nodes[right].min_layer)
        });
        for index in children {
            let spec = &plan.nodes[index];
            let area_type = if spec.min_layer > APPLICATION_LAYER {
                DisplayAreaType::AboveTasks
            } else if spec.max_layer < APPLICATION_LAYER {
                DisplayAreaType::BelowTasks
            } else {
                DisplayAreaType::Any
            };
            let area = match spec.kind {
                PlannedKind::Root | PlannedKind::SkippedTaskLeaf => continue,
                PlannedKind::TaskDisplayArea => AttachedArea::Task(Arc::clone(tda)),
                PlannedKind::ImeContainer => AttachedArea::Ime(Arc::clone(ime)),
                PlannedKind::Feature(feature_index) => {
                    let (name, id, dimmable) = plan.feature_name_and_id(feature_index);
                    let name = format!("{name}:{}:{}", spec.min_layer, spec.max_layer);
                    AttachedArea::Node(DisplayAreaNode::new_feature(service, atm,
                        area_type, &name, id, dimmable))
                }
                PlannedKind::Tokens => {
                    let name = format!("Leaf:{}:{}", spec.min_layer, spec.max_layer);
                    AttachedArea::Node(DisplayAreaNode::new_tokens(service, atm,
                        area_type, &name))
                }
            };
            let object = area.object();
            if object.has_parent() {
                return Err(io::Error::new(io::ErrorKind::InvalidInput,
                    "DisplayArea child is already attached").into());
            }
            // Java addChild inserts first, then sets parent; a Surface creation
            // failure leaves the already-added child visible to constructor cleanup.
            parent.add_child(Arc::clone(&object));
            object.set_parent(parent.weak_parent())?;
            parent.weak_parent().adjust_tree_weight(object.tree_weight()?)?;
            parent.check_attached_child_type(&object)?;
            let mut builder = display.make_policy_child_surface_builder(service)?;
            builder.set_container_layer().set_name_utf16(&object.area_name())
                .set_parent(parent.surface()
                    .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?)
                .set_callsite("WindowContainer.setInitialSurfaceControlProperties");
            if matches!(spec.kind, PlannedKind::TaskDisplayArea) {
                builder.set_effect_layer();
            }
            let surface = builder.build().map_err(|error| error.into_callback_failure())?;
            object.set_surface_control(Arc::clone(&surface));
            // Before onDisplayChanged, every new child still owns a local
            // pending Transaction. Its show lives there, while the parent's
            // assignChildLayers writes to that parent's pending Transaction.
            // DisplayContent merges child transactions only after the first
            // configureSurfaces apply, matching WindowContainer's ordering.
            {
                let mut child_pending = PendingTransactionLease::new(
                    object.pending_transaction()?).map_err(|error|
                    io::Error::new(io::ErrorKind::Other, error))?;
                child_pending.transaction().show(&surface)?;
            }
            parent.assign_child_layers(pending)?;
            match (&area, spec.kind) {
                (AttachedArea::Node(node), PlannedKind::Feature(feature_index)) => {
                    let (_, id, _) = plan.feature_name_and_id(feature_index);
                    feature_areas.entry(id).or_default().push(Arc::clone(node));
                }
                (_, PlannedKind::Tokens | PlannedKind::ImeContainer) => {
                    for slot in &mut area_for_layer[spec.min_layer..=spec.max_layer] {
                        *slot = Some(Arc::clone(&object));
                    }
                }
                _ => {}
            }
            let next_parent = if let AttachedArea::Node(node) = &area {
                Some(ParentArea::Node(Arc::clone(node)))
            } else { None };
            if let Some(next_parent) = next_parent {
                Self::attach_children(plan, index, next_parent, service, atm, display,
                    tda, ime, pending, feature_areas, area_for_layer)?;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn default_task_display_area(&self) -> Arc<TaskDisplayArea> {
        Arc::clone(&self.default_task_display_area)
    }

    pub(in crate::window_manager) fn windowed_magnification_root_surface(&self,
        display: &Arc<DisplayContent>) -> Option<Arc<SurfaceControl>> {
        let areas = display.policy_display_areas_for_feature(FEATURE_WINDOWED_MAGNIFICATION);
        let area = (areas.len() == 1).then(|| &areas[0])?;
        // This feature was the first Root child in DefaultProvider's policy.
        let children = display.policy_area_child_snapshot();
        children.iter().any(|child| child.surface_control()
            .zip(area.surface_control())
            .map_or(false, |(left, right)| Arc::ptr_eq(&left, &right)))
            .then(|| area.surface_control()).flatten()
    }
}
