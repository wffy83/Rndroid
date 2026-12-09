// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! VectorDrawable's exclusive HWUI tree and shared, explicitly releasable tree reference.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_path_parser::{parser_string, PathData};
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;

#[link(name = "native_hwui")]
extern "C" {
    fn native_hwui_vector_node_create(kind: i32, copy: *const c_void) -> *mut c_void;
    fn native_hwui_vector_node_destroy(node: *mut c_void);
    fn native_hwui_vector_group_add(group: *mut c_void, child: *mut c_void);
    fn native_hwui_vector_tree_create(root: *mut c_void, copy: *const c_void) -> *mut c_void;
    fn native_hwui_vector_tree_release(tree: *mut c_void);
    fn native_hwui_vector_tree_set_viewport(tree: *mut c_void, width: f32, height: f32);
    fn native_hwui_vector_tree_set_alpha(tree: *mut c_void, alpha: f32) -> i32;
    fn native_hwui_vector_tree_get_alpha(tree: *const c_void) -> f32;
    fn native_hwui_vector_tree_set_allow_caching(tree: *mut c_void, allow: i32);
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn native_hwui_vector_tree_draw(tree: *mut c_void, canvas: *mut c_void, filter: *mut c_void,
        left: i32, top: i32, right: i32, bottom: i32, mirror: bool, reuse: bool) -> i32;
    fn native_hwui_vector_group_get(group: *mut c_void, values: *mut f32) -> i32;
    fn native_hwui_vector_group_update(group: *mut c_void, values: *const f32);
    fn native_hwui_vector_node_set_name(node: *mut c_void, name: *const c_char);
    fn native_hwui_vector_path_set_string(
        node: *mut c_void,
        text: *const c_char,
        length: usize,
        error: *mut *mut c_char,
    ) -> i32;
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn native_hwui_vector_path_set_data(node: *mut c_void, data: *const c_void);
    fn native_hwui_path_parser_error_destroy(error: *mut c_char);
    fn native_hwui_vector_full_path_get(node: *mut c_void, values: *mut u32) -> i32;
    fn native_hwui_vector_full_path_update(node: *mut c_void, values: *const u32);
    fn native_hwui_vector_full_path_clear_gradients(node: *mut c_void);
    fn native_hwui_vector_full_path_set_color(node: *mut c_void, stroke: i32, color: u32);
}

#[derive(Debug)]
struct TreePointer(NonNull<c_void>);
// SAFETY: This is the sole retained reference to a native tree with no thread affinity.
// TreeReference serializes reference release; its VectorTree owner serializes native use.
unsafe impl Send for TreePointer {}

#[derive(Debug)]
struct TreeReference(Mutex<Option<TreePointer>>);

impl TreeReference {
    fn release(&self) {
        let tree = self.0.lock().unwrap().take();
        if let Some(tree) = tree {
            // SAFETY: create transferred exactly one original VirtualLightRefBase reference.
            unsafe { native_hwui_vector_tree_release(tree.0.as_ptr()) };
        }
    }
    fn pointer(&self) -> Result<*mut c_void, DrawableError> {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .map(|tree| tree.0.as_ptr())
            .ok_or_else(|| DrawableError::Invalid("VectorDrawable tree was released".to_owned()))
    }
}
impl Drop for TreeReference {
    fn drop(&mut self) {
        self.release();
    }
}

#[derive(Debug)]
pub(crate) struct Node {
    pointer: NonNull<c_void>,
    kind: i32,
    detached: bool,
    tree: Option<Arc<TreeReference>>,
    children: Vec<Arc<Mutex<Node>>>,
    pub(crate) name: Option<String>,
    pub(crate) theme_attrs: Option<Arc<[u32]>>,
    pub(crate) changing_configurations: u32,
    is_stateful: bool,
    path_data: Option<StoredPathData>,
    pub(crate) fill_colors: Option<ColorStateList>,
    pub(crate) stroke_colors: Option<ColorStateList>,
}

#[derive(Debug)]
enum StoredPathData {
    Owned(PathData),
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    Shared(Arc<Mutex<PathData>>),
}
impl StoredPathData {
    fn with_data<T>(&self, read: impl FnOnce(&PathData) -> T) -> T {
        match self {
            Self::Owned(data) => read(data),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            Self::Shared(data) => read(&data.lock().unwrap()),
        }
    }
}
// SAFETY: Node owns its detached allocation or borrows the tree-owned allocation. All shared
// node references are Arc<Mutex<Node>>; operations additionally remain inside their owning
// VectorTree's exclusive construction or state lock. No native node handle is exported.
// The original HWUI staging nodes and separately owned PathData have no construction-thread
// affinity. This does not permit concurrent unsynchronized native tree mutation or drawing.
unsafe impl Send for Node {}
impl Node {
    pub(crate) fn stateful(&self) -> bool {
        if self.kind == 0 {
            self.is_stateful
        } else {
            self.fill_colors.is_some() || self.stroke_colors.is_some()
        }
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn has_focus_state_specified(&self) -> Result<bool, DrawableError> {
        if self.kind == 0 {
            let mut result = false;
            for child in &self.children {
                let child = child.lock().unwrap();
                if child.stateful() { result |= child.has_focus_state_specified()?; }
            }
            Ok(result)
        } else if self.kind == 1 {
            // Original VFullPath intentionally requires BOTH CSL properties.
            Ok(self.stroke_colors.as_ref().map_or(false, super::color_has_focus)
                && self.fill_colors.as_ref().map_or(false, super::color_has_focus))
        } else { Ok(false) }
    }
    fn on_state_change(&self, state: Option<&[u32]>) -> Result<bool, DrawableError> {
        let mut changed = false;
        if self.kind == 0 {
            for child in &self.children {
                let child = child.lock().unwrap();
                if child.stateful() {
                    changed |= child.on_state_change(state)?;
                }
            }
        } else if self.kind == 1 {
            // Original VFullPath updates stroke first, then fill, using native current colors.
            for (color, stroke, index) in [(&self.stroke_colors, 1, 1), (&self.fill_colors, 0, 3)] {
                if let Some(color) = color {
                    let old = self.full_path_properties()?[index];
                    let new = color.get_color_for_state(state, old)?;
                    if old != new {
                        changed = true;
                        // SAFETY: live FullPath, original individual staging setter.
                        unsafe {
                            native_hwui_vector_full_path_set_color(
                                self.pointer.as_ptr(),
                                stroke,
                                new,
                            )
                        };
                    }
                }
            }
        }
        Ok(changed)
    }
    pub(crate) fn can_apply_theme(&self) -> bool {
        if self.kind == 2 {
            return false;
        }
        if self.theme_attrs.is_some() {
            return true;
        }
        if self.kind == 0 {
            self.children
                .iter()
                .any(|child| child.lock().unwrap().can_apply_theme())
        } else {
            self.fill_colors
                .as_ref()
                .map_or(false, ColorStateList::can_apply_theme)
                || self
                    .stroke_colors
                    .as_ref()
                    .map_or(false, ColorStateList::can_apply_theme)
        }
    }
    pub(crate) fn root() -> Result<Self, DrawableError> {
        Self::new(0)
    }
    pub(crate) fn kind(&self) -> i32 { self.kind }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn animator_native_pointer(&self) -> *mut c_void { self.pointer.as_ptr() }
    pub(crate) fn children(&self) -> Vec<Arc<Mutex<Node>>> { self.children.clone() }
    pub(crate) fn include_stateful(&mut self, value: bool) { self.is_stateful |= value; }
    pub(crate) fn set_path_color(&self, stroke: bool, color: u32) {
        // SAFETY: applyTheme borrows the same live FullPath under its state lock.
        unsafe { native_hwui_vector_full_path_set_color(self.pointer.as_ptr(),
            i32::from(stroke), color) };
    }
    pub(crate) fn clip_path() -> Result<Self, DrawableError> {
        Self::new(2)
    }
    pub(crate) fn full_path() -> Result<Self, DrawableError> {
        Self::new(1)
    }
    fn new(kind: i32) -> Result<Self, DrawableError> {
        // SAFETY: internal kind selects the original no-arg node; null means no copy.
        let pointer = unsafe { native_hwui_vector_node_create(kind, std::ptr::null()) };
        Ok(Self {
            pointer: NonNull::new(pointer)
                .ok_or_else(|| DrawableError::Bridge("HWUI Group allocation failed".to_owned()))?,
            kind,
            detached: true,
            tree: None,
            children: Vec::new(),
            name: None,
            theme_attrs: None,
            changing_configurations: 0,
            is_stateful: false,
            path_data: None,
            fill_colors: None,
            stroke_colors: None,
        })
    }
    fn copied(
        &self,
        targets: &mut BTreeMap<String, Target>,
    ) -> Result<Arc<Mutex<Self>>, DrawableError> {
        if let Some(tree) = &self.tree {
            tree.pointer()?;
        }
        // VPath's base constructor copies its independent PathData before native node creation.
        let path_data = self
            .path_data
            .as_ref()
            .map(|data| data.with_data(PathData::copied).map(StoredPathData::Owned))
            .transpose()
            .map_err(|error| DrawableError::Original(error.into_failure()))?;
        // SAFETY: kind is retained from construction and the source tree remains owned here.
        let pointer = unsafe { native_hwui_vector_node_create(self.kind, self.pointer.as_ptr()) };
        let copy = Arc::new(Mutex::new(Self {
            pointer: NonNull::new(pointer)
                .ok_or_else(|| DrawableError::Bridge("HWUI node copy failed".to_owned()))?,
            kind: self.kind,
            detached: true,
            tree: None,
            children: Vec::new(),
            name: self.name.clone(),
            theme_attrs: self.theme_attrs.clone(),
            changing_configurations: self.changing_configurations,
            is_stateful: self.is_stateful,
            path_data,
            fill_colors: self.fill_colors.clone(),
            stroke_colors: self.stroke_colors.clone(),
        }));
        if self.kind == 0 {
            if let Some(name) = &self.name {
                targets.insert(name.clone(), Target::Node(copy.clone()));
            }
        }
        for child in &self.children {
            let child = child.lock().unwrap().copied(targets)?;
            copy.lock().unwrap().add_child(child.clone());
            let metadata = child.lock().unwrap();
            if metadata.kind != 0 {
                if let Some(name) = &metadata.name {
                    targets.insert(name.clone(), Target::Node(child.clone()));
                }
            }
        }
        Ok(copy)
    }
    fn set_tree(&mut self, tree: Option<Arc<TreeReference>>) {
        self.tree = tree.clone();
        for child in &mut self.children {
            child.lock().unwrap().set_tree(tree.clone());
        }
    }
    pub(crate) fn add_child(&mut self, child: Arc<Mutex<Node>>) {
        let mut node = child.lock().unwrap();
        assert_eq!(self.kind, 0);
        assert!(node.detached);
        // SAFETY: the detached child is transferred once into this live original Group.
        unsafe { native_hwui_vector_group_add(self.pointer.as_ptr(), node.pointer.as_ptr()) };
        node.detached = false;
        self.children.push(child.clone());
        self.is_stateful |=
            node.is_stateful || node.fill_colors.is_some() || node.stroke_colors.is_some();
    }
    pub(crate) fn full_path_properties(&self) -> Result<[u32; 12], DrawableError> {
        assert_eq!(self.kind, 1);
        let mut values = [0; 12];
        // SAFETY: original FullPath and twelve writable 32-bit slots.
        if unsafe { native_hwui_vector_full_path_get(self.pointer.as_ptr(), values.as_mut_ptr()) }
            == 0
        {
            return Err(DrawableError::Bridge(
                "inconsistent FullPath property count".to_owned(),
            ));
        }
        Ok(values)
    }
    pub(crate) fn clear_gradients(&self) {
        assert_eq!(self.kind, 1);
        // SAFETY: called only for the reached non-gradient color branch on a live FullPath.
        unsafe { native_hwui_vector_full_path_clear_gradients(self.pointer.as_ptr()) };
    }
    pub(crate) fn update_full_path(&self, values: &[u32; 12]) {
        assert_eq!(self.kind, 1);
        // SAFETY: original FullPath and its exact primitive slot order.
        unsafe { native_hwui_vector_full_path_update(self.pointer.as_ptr(), values.as_ptr()) };
    }
    pub(crate) fn group_properties(&self) -> Result<[f32; 7], DrawableError> {
        assert_eq!(self.kind, 0);
        let mut values = [0.0; 7];
        // SAFETY: inflation owns a live Group and a seven-float output buffer.
        if unsafe { native_hwui_vector_group_get(self.pointer.as_ptr(), values.as_mut_ptr()) } == 0
        {
            return Err(DrawableError::Bridge(
                "inconsistent Group property count".to_owned(),
            ));
        }
        Ok(values)
    }
    pub(crate) fn update_group(&self, values: &[f32; 7]) {
        assert_eq!(self.kind, 0);
        // SAFETY: original Group with exactly seven properties; synchronous staging update.
        unsafe { native_hwui_vector_group_update(self.pointer.as_ptr(), values.as_ptr()) };
    }
    pub(crate) fn set_name(&mut self, name: String) -> Result<(), DrawableError> {
        // Preserve the bytes the original HWUI Node received from GetStringUTFChars,
        // including encoded NUL and ART's four-byte supplementary-character extension.
        let native = parser_string(&name.to_utf16_vec());
        self.name = Some(name);
        // SAFETY: original Node copies the synchronous, NUL-terminated name.
        unsafe { native_hwui_vector_node_set_name(self.pointer.as_ptr(), native.as_ptr()) };
        Ok(())
    }
    pub(crate) fn set_path_string(&mut self, text: &str) -> Result<(), DrawableError> {
        assert!(self.kind == 1 || self.kind == 2);
        let units = text.to_utf16_vec();
        let data = PathData::parse(Some(&units)).map_err(|error| DrawableError::Original(error.into_failure()))?;
        self.path_data = Some(StoredPathData::Owned(data));
        let native = parser_string(&units);
        let length = units.len();
        let mut error = std::ptr::null_mut();
        // SAFETY: this live Path gets the original second parse and staging update.
        let success = unsafe {
            native_hwui_vector_path_set_string(
                self.pointer.as_ptr(),
                native.as_ptr(),
                length,
                &mut error,
            )
        };
        if success != 0 {
            return Ok(());
        }
        let message = if error.is_null() {
            "Vector Path parse failed".to_owned()
        } else {
            // SAFETY: the HWUI failure transferred its allocated error string.
            let message = unsafe { CStr::from_ptr(error) }
                .to_string_lossy()
                .into_owned();
            unsafe { native_hwui_path_parser_error_destroy(error) };
            message
        };
        Err(DrawableError::Invalid(message))
    }
}
impl Drop for Node {
    fn drop(&mut self) {
        if self.detached {
            // SAFETY: attached nodes are deleted by their original C++ Group/Tree, never here.
            unsafe { native_hwui_vector_node_destroy(self.pointer.as_ptr()) };
        }
    }
}

#[derive(Debug)]
pub(crate) struct VectorTree {
    pub(crate) root: Arc<Mutex<Node>>,
    tree: Arc<TreeReference>,
    pub(crate) properties: RootProperties,
    pub(crate) targets: BTreeMap<String, Target>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    cached: CacheProperties,
}

// Original VectorDrawableState cache snapshots hold shallow object references.
// They are not another cache authority or native bitmap allocation.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
#[derive(Debug, Default)]
struct CacheProperties {
    theme_attrs: Option<Arc<[u32]>>,
    tint: Option<ColorStateList>,
    blend_mode: Option<i32>,
    auto_mirrored: bool,
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) struct RecordingDraw {
    tree: Arc<TreeReference>,
    bounds: Rect,
    mirror: bool,
    reuse: bool,
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl RecordingDraw {
    pub(crate) unsafe fn draw(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
        filter: *mut c_void) -> Result<(), DrawableError> {
        use crate::native_canvas::BaseCanvas;

        let tree = self.tree.pointer()?;
        canvas.with_raster_pixels(&mut || {
            native_hwui_vector_tree_draw(tree, canvas.native_handle(), filter,
                self.bounds.left, self.bounds.top, self.bounds.right, self.bounds.bottom,
                self.mirror, self.reuse);
        });
        // The pixel delta feeds only VMRuntime/GC native-allocation accounting.
        // The mature HWUI Tree retains its real hardware/software cache itself.
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) enum Target {
    Root,
    Node(Arc<Mutex<Node>>),
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
#[derive(Debug)]
struct VectorProperty(crate::native_value_animator::animator_inflater::ValueType, &'static str);

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
use crate::native_value_animator::animator_inflater::{AnimatorProperty, ValueType};

// This order corresponds to the native group and full-path property buffers.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
static GROUP_PROPERTIES: [VectorProperty; 7] = [
    VectorProperty(ValueType::Float, "rotation"),
    VectorProperty(ValueType::Float, "pivotX"),
    VectorProperty(ValueType::Float, "pivotY"),
    VectorProperty(ValueType::Float, "scaleX"),
    VectorProperty(ValueType::Float, "scaleY"),
    VectorProperty(ValueType::Float, "translateX"),
    VectorProperty(ValueType::Float, "translateY"),
];

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
static FULL_PATH_PROPERTIES: [VectorProperty; 8] = [
    VectorProperty(ValueType::Float, "strokeWidth"),
    VectorProperty(ValueType::Int, "strokeColor"),
    VectorProperty(ValueType::Float, "strokeAlpha"),
    VectorProperty(ValueType::Int, "fillColor"),
    VectorProperty(ValueType::Float, "fillAlpha"),
    VectorProperty(ValueType::Float, "trimPathStart"),
    VectorProperty(ValueType::Float, "trimPathEnd"),
    VectorProperty(ValueType::Float, "trimPathOffset"),
];

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
static PATH_DATA_PROPERTY: VectorProperty = VectorProperty(ValueType::Path, "pathData");
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
static ROOT_ALPHA_PROPERTY: VectorProperty = VectorProperty(ValueType::Float, "alpha");

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
fn vector_property_unavailable() -> native_handler_runtime::CallbackFailure {
    native_throwable_sdk::unsupported_operation_message(Some(
        &"VectorDrawable UI Property does not match the target".to_utf16_vec()))
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl AnimatorProperty for VectorProperty {
    fn value_type(&self) -> ValueType { self.0 }
    fn get_value(&self, target: &(dyn std::any::Any + Send + Sync))
        -> Result<crate::native_value_animator::animator_inflater::PropertyValue, native_handler_runtime::CallbackFailure> {
        use crate::native_value_animator::animator_inflater::{PropertyValue, ValueType};
        use native_handler_runtime::CallbackFailure;
        if let Some(node) = target.downcast_ref::<Mutex<Node>>() {
            let mut node = node.lock().unwrap();
            if node.kind != 0 && self.1 == "pathData" {
                // Only an animator with an omitted endpoint needs a second owner of mPathData.
                let current = node.path_data.take().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let data = match current {
                    StoredPathData::Owned(data) => Arc::new(Mutex::new(data)),
                    StoredPathData::Shared(data) => data,
                };
                node.path_data = Some(StoredPathData::Shared(data.clone()));
                return Ok(PropertyValue::Path(data));
            }
            if node.kind == 0 {
                if let Some(index) = GROUP_PROPERTIES.iter().position(|property| property.1 == self.1) {
                    return node.group_properties().map(|values| PropertyValue::Float(values[index]))
                        .map_err(CallbackFailure::new);
                }
            }
            if node.kind == 1 {
                if let Some(index) = FULL_PATH_PROPERTIES.iter().position(|property| property.1 == self.1) {
                    let values = node.full_path_properties().map_err(CallbackFailure::new)?;
                    return Ok(if self.0 == ValueType::Int { PropertyValue::Int(values[index] as i32) }
                        else { PropertyValue::Float(f32::from_bits(values[index])) });
                }
            }
        }
        if self.1 == "alpha" {
            if let Some(tree) = target.downcast_ref::<Mutex<Option<VectorTree>>>() {
                return tree.lock().unwrap().as_ref().ok_or_else(vector_property_unavailable)?
                    .alpha().map(PropertyValue::Float).map_err(CallbackFailure::new);
            }
        }
        Err(vector_property_unavailable())
    }
    fn set_value(&self, target: &(dyn std::any::Any + Send + Sync), value: crate::native_value_animator::animator_inflater::PropertyValue)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        use crate::native_value_animator::animator_inflater::PropertyValue;
        use native_handler_runtime::CallbackFailure;
        if let Some(node) = target.downcast_ref::<Mutex<Node>>() {
            let node = node.lock().unwrap();
            match &value {
                PropertyValue::Float(value) if node.kind == 0 => {
                    if let Some(index) = GROUP_PROPERTIES.iter().position(|property| property.1 == self.1) {
                        let mut properties = node.group_properties().map_err(CallbackFailure::new)?;
                        if properties[index] != *value { properties[index] = *value; node.update_group(&properties); }
                        return Ok(());
                    }
                }
                PropertyValue::Float(value) if node.kind == 1 => {
                    if let Some(index) = FULL_PATH_PROPERTIES.iter().position(|property| property.1 == self.1) {
                        let mut properties = node.full_path_properties().map_err(CallbackFailure::new)?;
                        if f32::from_bits(properties[index]) != *value {
                            properties[index] = value.to_bits();
                            node.update_full_path(&properties);
                        }
                        return Ok(());
                    }
                }
                PropertyValue::Int(value) if node.kind == 1 && matches!(self.1, "strokeColor" | "fillColor") => {
                    node.set_path_color(self.1 == "strokeColor", *value as u32);
                    return Ok(());
                }
                PropertyValue::Path(value) if node.kind != 0 && self.1 == "pathData" => {
                    let current = node.path_data.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let same = matches!(current, StoredPathData::Shared(data) if Arc::ptr_eq(data, value));
                    current.with_data(|current| {
                        if !same { current.set_path_data(&value.lock().unwrap()); }
                        if node.tree.as_ref().is_some_and(|tree| tree.pointer().is_ok()) {
                            // A live staging node copies the data during the original native setter.
                            unsafe { native_hwui_vector_path_set_data(node.pointer.as_ptr(), current.native_ptr()) };
                        }
                    });
                    return Ok(());
                }
                _ => {}
            }
        }
        if self.1 == "alpha" {
            if let (Some(tree), PropertyValue::Float(value)) = (target.downcast_ref::<Mutex<Option<VectorTree>>>(), value) {
                return tree.lock().unwrap().as_ref().ok_or_else(vector_property_unavailable)?
                    .set_alpha(value).map(|_| ()).map_err(CallbackFailure::new);
            }
        }
        Err(vector_property_unavailable())
    }
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl VectorTree {
    pub(crate) fn animator_native_pointer(&self) -> Result<*mut c_void, DrawableError> {
        self.tree.pointer()
    }
    pub(crate) fn target_allocation(shared: &Arc<Mutex<Option<Self>>>, name: Option<&str>)
        -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        let target = shared.lock().unwrap();
        match target.as_ref()?.targets.get(name?)? {
            Target::Root => Some(shared.clone()),
            Target::Node(node) => Some(node.clone()),
        }
    }
    pub(crate) fn prepare_recording(&mut self, bounds: Rect, rtl: bool) -> RecordingDraw {
        let same_theme = match (&self.cached.theme_attrs, &self.properties.theme_attrs) {
            (None, None) => true, (Some(a), Some(b)) => Arc::ptr_eq(a, b), _ => false,
        };
        let same_tint = match (&self.cached.tint, &self.properties.tint) {
            (None, None) => true,
            (Some(a), Some(b)) => unsafe {
                crate::native_color_state_list::same_instance_borrowed(a.as_native_handle(), b.as_native_handle())
            },
            _ => false,
        };
        let reuse = !self.properties.cache_dirty && same_theme && same_tint
            && self.cached.blend_mode == self.properties.blend_mode
            && self.cached.auto_mirrored == self.properties.auto_mirrored;
        if !reuse {
            self.cached.theme_attrs = self.properties.theme_attrs.clone();
            self.cached.tint = self.properties.tint.clone();
            self.cached.blend_mode = self.properties.blend_mode;
            self.cached.auto_mirrored = self.properties.auto_mirrored;
            self.properties.cache_dirty = false;
        }
        RecordingDraw { tree: self.tree.clone(), bounds,
            mirror: self.properties.auto_mirrored && rtl, reuse }
    }
    pub(crate) fn target_property(&self, target: Option<&str>, property: Option<&str>)
        -> Option<&'static dyn AnimatorProperty> {
        let target = self.targets.get(target?)?;
        let name = property?;
        let property = match target {
            Target::Root => (name == ROOT_ALPHA_PROPERTY.1).then_some(&ROOT_ALPHA_PROPERTY),
            Target::Node(node) => {
                let kind = node.lock().unwrap().kind;
                let path_data = (name == PATH_DATA_PROPERTY.1).then_some(&PATH_DATA_PROPERTY);
                match kind {
                    0 => GROUP_PROPERTIES.iter().find(|property| property.1 == name),
                    1 => FULL_PATH_PROPERTIES.iter().find(|property| property.1 == name).or(path_data),
                    2 => path_data,
                    _ => unreachable!("original Vector node kinds"),
                }
            }
        };
        property.map(|property| property as &dyn AnimatorProperty)
    }
}

/// VectorDrawableState's root metadata. Copies share the original theme row and tint owner.
#[derive(Clone, Debug)]
pub(crate) struct RootProperties {
    pub(crate) theme_attrs: Option<Arc<[u32]>>,
    pub(crate) changing_configurations: u32,
    pub(crate) tint: Option<ColorStateList>,
    pub(crate) blend_mode: Option<i32>,
    pub(crate) auto_mirrored: bool,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) viewport_width: f32,
    pub(crate) viewport_height: f32,
    pub(crate) optical_insets: Insets,
    pub(crate) name: Option<String>,
    pub(crate) density: i32,
    pub(crate) cache_dirty: bool,
}
impl Default for RootProperties {
    fn default() -> Self {
        Self {
            theme_attrs: None,
            changing_configurations: 0,
            tint: None,
            blend_mode: Some(5),
            auto_mirrored: false,
            width: 0,
            height: 0,
            viewport_width: 0.0,
            viewport_height: 0.0,
            optical_insets: Insets::default(),
            name: None,
            density: 160,
            cache_dirty: false,
        }
    }
}
impl RootProperties {
    pub(crate) fn set_density(&mut self, target: i32) {
        let source = self.density;
        if source == target {
            return;
        }
        self.density = target;
        self.width = gradient_scale_pixels(self.width, source, target, true);
        self.height = gradient_scale_pixels(self.height, source, target, true);
        for inset in [
            &mut self.optical_insets.left,
            &mut self.optical_insets.top,
            &mut self.optical_insets.right,
            &mut self.optical_insets.bottom,
        ] {
            *inset = gradient_scale_pixels(*inset, source, target, false);
        }
    }
}
impl VectorTree {
    pub(crate) fn set_allow_caching(&self, allow: bool) -> Result<(), DrawableError> {
        // SAFETY: the original exclusive Tree remains live throughout this setter.
        unsafe {
            native_hwui_vector_tree_set_allow_caching(self.tree.pointer()?, i32::from(allow))
        };
        Ok(())
    }
    pub(crate) fn pixel_size(&self) -> f32 {
        let p = &self.properties;
        if p.width == 0 || p.height == 0 || p.viewport_width == 0.0 || p.viewport_height == 0.0 {
            return 1.0;
        }
        let x = p.viewport_width / p.width as f32;
        let y = p.viewport_height / p.height as f32;
        // Math.min propagates NaN and preserves the negative zero, unlike f32::min's NaN rule.
        if x.is_nan() {
            x
        } else if y.is_nan() {
            y
        } else if x == 0.0 && y == 0.0 {
            f32::from_bits(x.to_bits() | y.to_bits())
        } else if x <= y {
            x
        } else {
            y
        }
    }
    pub(crate) fn is_stateful(&self) -> Result<bool, DrawableError> {
        Ok(self.properties
            .tint
            .as_ref()
            .map_or(Ok(false), ColorStateList::is_stateful)?
            || self.root.lock().unwrap().stateful())
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn has_focus_state_specified(&self) -> Result<bool, DrawableError> {
        Ok(self.properties.tint.as_ref().map_or(false, super::color_has_focus)
            || self.root.lock().unwrap().has_focus_state_specified()?)
    }
    pub(crate) fn on_state_change(&mut self, state: Option<&[u32]>) -> Result<bool, DrawableError> {
        let changed = self.root.lock().unwrap().on_state_change(state)?;
        if changed {
            self.properties.cache_dirty = true;
        }
        Ok(changed)
    }
    pub(crate) fn can_apply_theme(&self) -> bool {
        self.properties.theme_attrs.is_some()
            || self.root.lock().unwrap().can_apply_theme()
            || self
                .properties
                .tint
                .as_ref()
                .map_or(false, ColorStateList::can_apply_theme)
    }
    pub(crate) fn changing_configurations(&self) -> u32 {
        self.properties.changing_configurations
            | self
                .properties
                .tint
                .as_ref()
                .map_or(0, ColorStateList::changing_configurations)
    }
    pub(crate) fn finish_inflate(&mut self) {
        self.root.lock().unwrap().set_tree(Some(self.tree.clone()));
    }
    fn own_tree(root: &mut Node, copy: *const c_void) -> Result<Arc<TreeReference>, DrawableError> {
        // SAFETY: root is a detached Group. The optional source is kept alive by the caller.
        let tree = unsafe { native_hwui_vector_tree_create(root.pointer.as_ptr(), copy) };
        let tree = NonNull::new(tree)
            .ok_or_else(|| DrawableError::Bridge("HWUI tree allocation failed".to_owned()))?;
        root.detached = false;
        Ok(Arc::new(TreeReference(Mutex::new(Some(TreePointer(tree))))))
    }
    pub(crate) fn new() -> Result<Self, DrawableError> {
        let mut root = Node::root()?;
        let tree = Self::own_tree(&mut root, std::ptr::null())?;
        root.set_tree(Some(tree.clone()));
        Ok(Self {
            root: Arc::new(Mutex::new(root)),
            tree,
            properties: RootProperties::default(),
            targets: BTreeMap::new(),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            cached: CacheProperties::default(),
        })
    }
    pub(crate) fn copied(&self) -> Result<Self, DrawableError> {
        let mut targets = BTreeMap::new();
        let root = self.root.lock().unwrap().copied(&mut targets)?;
        let tree = Self::own_tree(&mut root.lock().unwrap(), self.tree.pointer()?)?;
        let mut properties = self.properties.clone();
        // AOSP does not copy the bitmap cache bookkeeping into a new state.
        properties.cache_dirty = false;
        let mut copy = Self {
            root,
            tree,
            properties,
            targets,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            cached: CacheProperties::default(),
        };
        copy.set_viewport(
            self.properties.viewport_width,
            self.properties.viewport_height,
        )?;
        if let Some(name) = &copy.properties.name {
            copy.targets.insert(name.clone(), Target::Root);
        }
        copy.root.lock().unwrap().set_tree(Some(copy.tree.clone()));
        Ok(copy)
    }
    pub(crate) fn set_viewport(&mut self, width: f32, height: f32) -> Result<(), DrawableError> {
        self.properties.viewport_width = width;
        self.properties.viewport_height = height;
        // SAFETY: exclusive construction/state access to the live Tree's staging properties.
        unsafe { native_hwui_vector_tree_set_viewport(self.tree.pointer()?, width, height) };
        Ok(())
    }
    pub(crate) fn alpha(&self) -> Result<f32, DrawableError> {
        // SAFETY: validated live Tree under its owning state lock or exclusive construction.
        Ok(unsafe { native_hwui_vector_tree_get_alpha(self.tree.pointer()?) })
    }
    pub(crate) fn set_alpha(&self, alpha: f32) -> Result<bool, DrawableError> {
        // SAFETY: validated live Tree, original setter retains change/invalidation semantics.
        Ok(unsafe { native_hwui_vector_tree_set_alpha(self.tree.pointer()?, alpha) } != 0)
    }
    pub(crate) fn begin_inflate(&mut self) -> Result<(), DrawableError> {
        self.root.lock().unwrap().set_tree(None);
        // AOSP allocates the replacement Group before explicitly releasing the previous tree.
        let root = Node::root()?;
        self.root = Arc::new(Mutex::new(root));
        self.tree.release();
        self.tree = Self::own_tree(&mut self.root.lock().unwrap(), std::ptr::null())?;
        // onTreeConstructionFinished attaches nodes only after child inflation succeeds.
        Ok(())
    }
}

/// Dynamic VectorDrawable fields are not shared or reset by mutate().
#[derive(Debug)]
pub(crate) struct Local {
    target_density: i32,
    dirty: bool,
    width: i32,
    height: i32,
    insets: Insets,
    tint_filter: Option<crate::native_graphics_color_filter::PorterDuffColorFilter>,
    blend_filter: Option<crate::native_graphics_color_filter::BlendModeColorFilter>,
}
impl Default for Local {
    fn default() -> Self {
        Self {
            target_density: 0,
            dirty: true,
            width: 0,
            height: 0,
            insets: Insets::default(),
            tint_filter: None,
            blend_filter: None,
        }
    }
}
impl Local {
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn recording_filter(&self) -> Option<crate::native_graphics_color_filter::BlendModeColorFilter> {
        self.blend_filter.clone()
    }
    pub(crate) fn mark_dirty(&mut self) { self.dirty = true; }
    pub(crate) fn optical_insets(&mut self, properties: &RootProperties) -> Insets {
        self.size(properties, true);
        self.insets
    }
    pub(crate) fn update(
        &mut self,
        properties: &RootProperties,
        resource_density: Option<i32>,
        state: Option<&[u32]>,
        inflated: bool,
    ) -> Result<(), DrawableError> {
        let density = resource_density.unwrap_or(properties.density);
        let density = if density == 0 { 160 } else { density };
        if density != self.target_density {
            self.target_density = density;
            self.dirty = true;
        }
        self.dirty |= inflated;
        self.update_filters(properties, state)
    }
    pub(crate) fn update_filters(&mut self, properties: &RootProperties, state: Option<&[u32]>)
        -> Result<(), DrawableError> {
        let (Some(tint), Some(mode)) = (&properties.tint, properties.blend_mode) else {
            self.tint_filter = None; self.blend_filter = None; return Ok(());
        };
        let porter = match mode {
            0..=11 => Some(mode),
            12 => Some(16),
            13 => Some(14),
            14 => Some(15),
            15 => Some(17),
            16 => Some(12),
            17 => Some(13),
            _ => None,
        };
        if let Some(mode) = porter {
            let color = tint.get_color_for_state(state, 0)?;
            if self.tint_filter.as_ref().map_or(true, |filter| {
                filter.color() != color || filter.mode() != mode
            }) {
                self.tint_filter = Some(crate::native_graphics_color_filter::PorterDuffColorFilter::new(
                    color, mode,
                ));
            }
        } else {
            self.tint_filter = None;
        }
        let color = tint.get_color_for_state(state, 0)?;
        if self.blend_filter.as_ref().map_or(true, |filter| {
            filter.color() != color || filter.mode() != mode
        }) {
            self.blend_filter = Some(crate::native_graphics_color_filter::BlendModeColorFilter::new(
                color, mode,
            ));
        }
        Ok(())
    }
    pub(crate) fn size(&mut self, properties: &RootProperties, horizontal: bool) -> i32 {
        if self.dirty {
            let source = properties.density;
            let target = self.target_density;
            self.width = gradient_scale_pixels(properties.width, source, target, true);
            self.height = gradient_scale_pixels(properties.height, source, target, true);
            let insets = properties.optical_insets;
            self.insets = Insets {
                left: gradient_scale_pixels(insets.left, source, target, false),
                top: gradient_scale_pixels(insets.top, source, target, false),
                right: gradient_scale_pixels(insets.right, source, target, false),
                bottom: gradient_scale_pixels(insets.bottom, source, target, false),
            };
            self.dirty = false;
        }
        if horizontal {
            self.width
        } else {
            self.height
        }
    }
}
