// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! System and package resource access through their original configured AssetManagers.
use super::*;

#[cfg(not(native_framework_libcore))]
fn callback_failure(failure: *mut c_void) -> PackageResourcesError {
    // One same-version owner failure transfers its original Throwable and code lifetime.
    original_failure(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
}

pub(crate) fn original_failure(failure: native_handler_runtime::CallbackFailure) -> PackageResourcesError {
    PackageResourcesError::Original {
        is_exception: native_throwable_sdk::is_exception(&failure),
        not_found: native_throwable_sdk::has_catch_membership(&failure,
            native_throwable_sdk::CatchMembership::ResourcesNotFound), failure,
    }
}

#[cfg(not(native_framework_libcore))]
fn callback_handle(handle: *mut c_void, failure: *mut c_void)
    -> Result<NonNull<c_void>, PackageResourcesError> {
    if !failure.is_null() {
        return Err(callback_failure(failure));
    }
    Ok(NonNull::new(handle).expect("successful original Resources callback handle"))
}

/// Selected fields of one original TypedArray entry. Its string is read only
/// if the real caller reaches getString, from the same retained pool and
/// selected type/data, without resolving the array or resource again.
pub struct ResourceArrayId {
    source:SystemResourceAssets,id:u32,cookie:i32,kind:u8,data:u32,
}
impl ResourceArrayId {
    /// Original TypedArray.getResourceId(index,0).
    pub fn resource_id(&self)->u32{self.id}
    /// Original TypedArray.getString(index), including nullable coercion.
    pub fn string(&self)->Result<Option<String>,PackageResourcesError>{
        if self.kind==RESOURCE_VALUE_TYPE_STRING{
            self.source.read_string(self.cookie,self.data).map(Some)
        }else{
            typed_value::coerce_to_string(self.kind,self.data).map_err(|error|
                PackageResourcesError::Bridge(format!("TypedValue string coercion: {error:?}")))
        }
    }
}

/// Internal synchronous borrowing boundary implemented by the shared AssetManager owner.
#[cfg(not(native_framework_libcore))]
pub type SystemManagerReader = unsafe extern "C" fn(
    unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
    *mut c_void,
    *mut c_char,
    usize,
) -> bool;

/// Reads the originating ResourcesImpl's current DisplayMetrics.densityDpi.
/// The already-issued source retains its original owner; no Locale/configuration is rebuilt.
#[cfg(not(native_framework_libcore))]
pub type SystemDensityReader = unsafe extern "C" fn() -> i32;

/// ResourcesImpl-owned XML cache entry; returns a unique native parser retaining its XmlBlock.
#[cfg(not(native_framework_libcore))]
pub type SystemXmlReader =
    unsafe extern "C" fn(i32, *const c_char, u32, *mut c_char, usize, *mut i32,
        *mut c_void, unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut c_void),
        *mut *mut c_void)
        -> *mut c_void;

/// Original unthemed ResourcesImpl color lookup; returns an owned ColorStateList C handle.
#[cfg(not(native_framework_libcore))]
pub type SystemColorReader = unsafe extern "C" fn(u32, *mut *mut c_void) -> *mut c_void;

/// Borrowed exact TypedValue for the original system ResourcesImpl loaders.
#[repr(C)]
pub struct SystemResourceValue {
    /// Native ApkAssets cookie, before Java's +1 conversion.
    pub cookie: i32,
    /// Original resource value type.
    pub data_type: u8,
    /// Original value payload.
    pub data: u32,
    /// Requested resource ID.
    pub requested_id: u32,
    /// Selected resource ID.
    pub resolved_id: u32,
    /// Native configuration mask.
    pub configurations: u32,
    /// Selected density.
    pub density: u16,
    /// Nullable NUL-terminated string, borrowed synchronously.
    pub string: *const c_char,
}

/// Loads the supplied value without resolving its ID again; returns an owned color handle.
#[cfg(not(native_framework_libcore))]
pub type SystemColorValueReader =
    unsafe extern "C" fn(*const SystemResourceValue, *mut *mut c_void) -> *mut c_void;

/// Exact-value ResourcesImpl Drawable lookup, returning a unique shared Drawable owner handle.
#[cfg(not(native_framework_libcore))]
pub type SystemDrawableValueReader =
    unsafe extern "C" fn(*const SystemResourceValue, u16, u64, *mut *mut c_void) -> *mut c_void;

/// TypedValue.applyDimension using the original ResourcesImpl's DisplayMetrics.
#[cfg(not(native_framework_libcore))]
pub type SystemDimensionReader =
    unsafe extern "C" fn(u32, f32, *mut f32) -> *mut c_void;

/// Synchronously borrowed system Resources source for its original Drawable factories.
/// Contains a C graph pointer and original owner callbacks, never Rust objects or frozen qualifiers.
/// Its callbacks must remain loaded for every factory instance retaining this source.
#[cfg(not(native_framework_libcore))]
#[repr(C)]
pub struct SystemResourceSource {
    framework: *const c_void,
    ops: SystemResourceOperations,
}

#[cfg(not(native_framework_libcore))]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct SystemResourceOperations {
    density_reader: SystemDensityReader,
    reader: SystemManagerReader,
    xml_reader: SystemXmlReader,
    color_reader: SystemColorReader,
    color_value_reader: SystemColorValueReader,
    dimension_reader: SystemDimensionReader,
    drawable_value_reader: SystemDrawableValueReader,
}

/// System ResourcesImpl's assets and configuration, without fabricated Package or Theme facts.
#[derive(Clone, Debug)]
pub struct SystemResourceAssets {
    // Present only for a projection issued by the original same-process owner.
    // The C-only source view does not fabricate another AssetManager.mValue.
    text_value: Option<AssetManagerValue>,
    // A clone of the original owner's per-instance monitor, not a C function-address key.
    // Foreign C-only drawable descriptors do not carry Rust state or manufacture a lock;
    // Theme construction uses the original Resources owner's monitor-bearing projection.
    java_monitor: Option<Arc<parking_lot::ReentrantMutex<()>>>,
    // AssetManager.getSystem's original constructor has a null mLoaders array.
    loaders: AssetManagerLoaders,
    framework: FrameworkAssets,
    #[cfg(not(native_framework_libcore))]
    ops: SystemResourceOperations,
}

extern "C" {
    fn native_resource_manager_array_size(manager: *const c_void, resource_id: u32) -> i32;
    fn native_resource_manager_array_ids(
        manager: *const c_void,
        resource_id: u32,
        callback: unsafe extern "C" fn(*mut c_void, u32, i32, u8, u32),
        context: *mut c_void,
    ) -> i32;
    #[cfg(not(native_framework_libcore))]
    fn native_framework_assets_retain(assets: *const c_void) -> *mut c_void;
    fn native_resource_manager_resource_name(
        manager: *const c_void,
        id: u32,
        callback: NativeStringCallback,
        context: *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
    fn native_resource_manager_resource_package_name(manager: *const c_void, id: u32,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), context: *mut c_void) -> i32;
    fn native_resource_manager_resource_type_name(manager: *const c_void, id: u32,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), context: *mut c_void) -> i32;
    fn native_resource_manager_resource_entry_name(manager: *const c_void, id: u32,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), context: *mut c_void) -> i32;
    fn native_resource_manager_get_resource(
        manager: *const c_void,
        resource_id: u32,
        density: u16,
        resolve: bool,
        callback: NativeResourceValueCallback,
        context: *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> i32;
    fn native_resource_manager_get_array(
        manager: *const c_void,
        resource_id: u32,
        callback: NativeResourceValueCallback,
        context: *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
    fn native_resource_manager_read_asset(
        manager: *const c_void,
        cookie: i32,
        path: *const c_char,
        callback: NativeAssetBytesCallback,
        context: *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
    fn native_resource_manager_get_string(
        manager: *const c_void,
        cookie: i32,
        index: u32,
        callback: NativeStringCallback,
        context: *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
    fn native_resource_manager_open_system_xml_block(
        manager: *const c_void,
        framework: *const NativeFrameworkResources,
        cookie: i32,
        path: *const c_char,
        error: *mut c_char,
        capacity: usize,
        failure_kind: *mut i32,
    ) -> *mut NativeXmlBlock;
    fn native_resource_manager_retrieve_attributes(
        manager: *mut c_void,
        xml: *mut NativeCompiledXml,
        attributes: *const u32,
        count: usize,
        output: *mut NativeStyledResourceValue,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
    fn native_package_resources_retrieve_attributes(
        manager: *mut NativePackageResources,
        xml: *mut NativeCompiledXml,
        attributes: *const u32,
        count: usize,
        output: *mut NativeStyledResourceValue,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
}

impl SystemResourceAssets {
    pub(super) fn loaders(&self) -> AssetManagerLoaders { self.loaders }

    /// Shares the original native graph for framework lookups. The logical
    /// ApkAssets array, monitor and temporary value stay with their owner.
    #[cfg(native_framework_libcore)]
    pub(crate) fn lookup_source(&self) -> Self {
        Self {
            text_value: None,
            java_monitor: None,
            loaders: AssetManagerLoaders::None,
            framework: FrameworkAssets {
                native: self.framework.native.clone(),
                apk_assets: None,
            },
        }
    }

    /// Borrows C-only source facts for one synchronous original-owner call.
    /// No AssetManager or Resources cache lock is acquired or retained across the callback.
    #[cfg(not(native_framework_libcore))]
    pub fn with_native_source<T>(
        &self,
        call: impl FnOnce(*const SystemResourceSource) -> T,
    ) -> Result<T, PackageResourcesError> {
        let source = SystemResourceSource {
            framework: self.framework.as_native_handle(),
            ops: self.ops,
        };
        Ok(call(&source))
    }

    /// Retains the same ApkAssets graph and live configuration reader, not a qualifier snapshot.
    ///
    /// # Safety
    /// Source must be a live descriptor from with_native_source, borrowed only for this call.
    /// Its existing owner callbacks must remain loaded for the returned object's lifetime.
    /// This does not accept a pointer to a Rust SystemResourceAssets from another image.
    #[cfg(not(native_framework_libcore))]
    pub unsafe fn from_native_source(
        source: *const SystemResourceSource,
    ) -> Result<Self, PackageResourcesError> {
        if source.is_null() {
            return Err(PackageResourcesError::Bridge(
                "null system Resources source".to_owned(),
            ));
        }
        let source = &*source;
        let framework = FrameworkAssets::from_owned_native_handle(native_framework_assets_retain(
            source.framework,
        ))
        .map_err(|error| PackageResourcesError::Bridge(error.to_string()))?;
        Ok(Self::from_owner(
            framework,
            source.ops.density_reader,
            source.ops.reader,
            source.ops.xml_reader,
            source.ops.color_reader,
            source.ops.color_value_reader,
            source.ops.dimension_reader,
            source.ops.drawable_value_reader,
            None,
            None,
        ))
    }

    pub(super) fn apply_dimension(
        &self,
        unit: u32,
        value: f32,
    ) -> Result<f32, PackageResourcesError> {
        #[cfg(native_framework_libcore)]
        return crate::native_system_resources::apply_system_dimension(unit, value)
            .map_err(original_failure);
        #[cfg(not(native_framework_libcore))]
        {
            let mut result = 0.0;
            // SAFETY: The owner initializes output on success during this synchronous call.
            let failure = unsafe { (self.ops.dimension_reader)(unit, value, &mut result) };
            if failure.is_null() { Ok(result) } else { Err(callback_failure(failure)) }
        }
    }

    /// Reads the resource name using this same configured AssetManager and idmap graph.
    pub fn resource_name(&self, id: u32) -> Result<String, PackageResourcesError> {
        self.with_manager(|manager| {
            let mut state = StringCallbackState::default();
            let mut error = [0 as c_char; 512];
            // SAFETY: Manager is locked and the callback copies the borrowed resource name.
            let success = unsafe {
                native_resource_manager_resource_name(
                    manager,
                    id,
                    string_callback,
                    (&mut state as *mut StringCallbackState).cast(),
                    error.as_mut_ptr(),
                    error.len(),
                )
            };
            if let Some(error) = state.error {
                return Err(PackageResourcesError::Bridge(error));
            }
            if !success {
                return Err(package_bridge_error(&error));
            }
            state
                .value
                .ok_or_else(|| PackageResourcesError::Bridge("resource name missing".to_owned()))
        })
    }

    #[cfg(not(native_framework_libcore))]
    pub(super) fn color_handle(&self, id: u32) -> Result<NonNull<c_void>, PackageResourcesError> {
        let mut failure = std::ptr::null_mut();
        // SAFETY: The original ResourcesImpl supplies one owned ColorStateList handle.
        let handle = unsafe { (self.ops.color_reader)(id, &mut failure) };
        callback_handle(handle, failure)
    }

    #[cfg(not(native_framework_libcore))]
    pub(super) fn color_value_handle(
        &self,
        value: &ResolvedResourceValue,
    ) -> Result<NonNull<c_void>, PackageResourcesError> {
        let mut failure = std::ptr::null_mut();
        // SAFETY: The retaining source borrows its TypedValue and string during the owner call.
        let handle = value.with_native_value(|raw| unsafe {
            (self.ops.color_value_reader)(raw, &mut failure)
        })?;
        callback_handle(handle, failure)
    }

    /// Reconstitutes a borrowed TypedValue inside its original ResourcesImpl, not by ID lookup.
    ///
    /// # Safety
    /// Value must originate in this ResourcesImpl. Its nonnull string must be a live C string.
    pub unsafe fn borrow_resource_value(
        &self,
        value: &SystemResourceValue,
    ) -> Result<ResolvedResourceValue, PackageResourcesError> {
        let string_value = if value.string.is_null() {
            None
        } else {
            Some(
                CStr::from_ptr(value.string)
                    .to_str()
                    .map_err(|_| {
                        PackageResourcesError::Bridge("resource path is not UTF-8".to_owned())
                    })?
                    .to_owned(),
            )
        };
        Ok(ResolvedResourceValue {
            source: ResourceSource::System(self.clone()),
            requested_resource_id: value.requested_id,
            value: Arc::new(NativeResourceValueData {
                cookie: value.cookie,
                data_type: value.data_type,
                data: value.data,
                resolved_resource_id: value.resolved_id,
                changing_configurations: value.configurations,
                density: value.density,
                string_value,
            }),
        })
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn from_framework(
        framework: FrameworkAssets,
        java_monitor: Arc<parking_lot::ReentrantMutex<()>>,
        text_value: AssetManagerValue,
    ) -> Self {
        Self {
            text_value: Some(text_value),
            java_monitor: Some(java_monitor),
            loaders: AssetManagerLoaders::None,
            framework,
        }
    }

    // The original lookup selected all these fields already. Bind that same
    // value to the resident ResourcesImpl and its original Java monitor.
    #[cfg(native_framework_libcore)]
    pub(crate) fn bind_value(&self, value: &ResolvedResourceValue) -> ResolvedResourceValue {
        ResolvedResourceValue {
            source: ResourceSource::System(self.clone()),
            requested_resource_id: value.requested_resource_id,
            value: value.value.clone(),
        }
    }

    /// Binds the original ResourcesImpl state to the AssetManager owner, without reloading assets.
    ///
    /// # Safety
    /// Reader must synchronously borrow the exact manager retaining framework under its owner
    /// lock, invoke the callback at most once, retain no callback pointer, and remain loaded for
    /// this object's lifetime. XML reader must load through that same ResourcesImpl's cache,
    /// return an owned NativeCompiledXml handle, and retain no input buffer.
    /// Density reader must read that same Impl's
    /// current DisplayMetrics density, with no configuration reconstruction. Color reader must return a ColorStateList
    /// owner handle through that same ResourcesImpl's caches. Color-value reader must borrow
    /// the exact supplied value and string synchronously, without resolving its ID. Dimension reader must use that
    /// ResourcesImpl's metrics and borrow outputs only during the call. All entries must outlive
    /// this object. Drawable reader must use this same ResourcesImpl and return a unique handle
    /// allocated by the shared Drawable owner, never a Rust object from another image.
    #[cfg(not(native_framework_libcore))]
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn from_owner(
        framework: FrameworkAssets,
        density_reader: SystemDensityReader,
        reader: SystemManagerReader,
        xml_reader: SystemXmlReader,
        color_reader: SystemColorReader,
        color_value_reader: SystemColorValueReader,
        dimension_reader: SystemDimensionReader,
        drawable_value_reader: SystemDrawableValueReader,
        java_monitor: Option<Arc<parking_lot::ReentrantMutex<()>>>,
        text_value: Option<AssetManagerValue>,
    ) -> Self {
        Self {
            text_value,
            java_monitor,
            loaders: AssetManagerLoaders::None,
            framework,
            ops: SystemResourceOperations {
                density_reader,
                reader,
                xml_reader,
                color_reader,
                color_value_reader,
                dimension_reader,
                drawable_value_reader,
            },
        }
    }

    /// Live density field read used by original Drawable.resolveDensity.
    pub fn density_dpi(&self) -> i32 {
        #[cfg(native_framework_libcore)]
        return crate::native_system_resources::system_density_dpi();
        #[cfg(not(native_framework_libcore))]
        // SAFETY: The source is issued only after the ResourcesImpl is published.
        unsafe { (self.ops.density_reader)() }
    }

    #[cfg(not(native_framework_libcore))]
    pub(super) fn drawable_value_handle(
        &self,
        value: &ResolvedResourceValue,
        density: u16,
        uptime: u64,
    ) -> Result<Option<NonNull<c_void>>, PackageResourcesError> {
        let mut failure = std::ptr::null_mut();
        // SAFETY: The retaining source borrows its TypedValue during the owner call.
        let handle = value.with_native_value(|raw| unsafe {
            (self.ops.drawable_value_reader)(raw, density, uptime, &mut failure)
        })?;
        if !failure.is_null() { return Err(callback_failure(failure)); }
        // decodeImageDrawable catches IOException and can return null.
        Ok(NonNull::new(handle))
    }

    fn with_manager<T>(
        &self,
        read: impl FnOnce(*mut c_void) -> Result<T, PackageResourcesError>,
    ) -> Result<T, PackageResourcesError> {
        struct Call<F, T> {
            read: Option<F>,
            result: Option<Result<T, PackageResourcesError>>,
        }
        unsafe extern "C" fn invoke<F, T>(context: *mut c_void, manager: *mut c_void) -> bool
        where
            F: FnOnce(*mut c_void) -> Result<T, PackageResourcesError>,
        {
            let call = &mut *context.cast::<Call<F, T>>();
            let Some(read) = call.read.take() else { return false };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(manager)))
                .unwrap_or_else(|_| {
                    Err(PackageResourcesError::Bridge(
                        "system resource read panicked".to_owned(),
                    ))
                });
            let success = result.is_ok();
            call.result = Some(result);
            success
        }
        fn perform<F, T>(
            read: F,
            #[cfg(not(native_framework_libcore))] reader: SystemManagerReader,
        ) -> Result<T, PackageResourcesError>
        where
            F: FnOnce(*mut c_void) -> Result<T, PackageResourcesError>,
        {
            let mut call = Call {
                read: Some(read),
                result: None,
            };
            let mut error = [0 as c_char; 512];
            // SAFETY: Call owns its closure/result for the complete synchronous borrowing scope.
            let success = unsafe {
                #[cfg(native_framework_libcore)]
                let reader = crate::native_system_assets::with_configured_manager;
                reader(
                    invoke::<F, T>,
                    (&mut call as *mut Call<F, T>).cast(),
                    error.as_mut_ptr(),
                    error.len(),
                )
            };
            match call.result {
                Some(Ok(value)) if success => Ok(value),
                Some(Err(cause)) => Err(cause),
                _ => Err(package_bridge_error(&error)),
            }
        }
        perform(
            read,
            #[cfg(not(native_framework_libcore))]
            self.ops.reader,
        )
    }

    /// Resolves a resource using the configured system AssetManager and original reference rules.
    pub fn resolve_resource(
        &self,
        resource_id: u32,
        density: u16,
        resolve: bool,
    ) -> Result<ResolvedResourceValue, PackageResourcesError> {
        self.with_manager(|manager| {
            let mut state = ResourceValueCallbackState::default();
            let mut error = [0 as c_char; 512];
            // SAFETY: Manager is borrowed under its owner lock; the callback copies all values.
            let success = unsafe {
                native_resource_manager_get_resource(
                    manager,
                    resource_id,
                    density,
                    resolve,
                    resource_value_callback,
                    (&mut state as *mut ResourceValueCallbackState).cast(),
                    error.as_mut_ptr(),
                    error.len(),
                )
            };
            if success == 1 {
                return Err(PackageResourcesError::NotFound(format!("Resource ID #0x{resource_id:x}")));
            }
            resolved_resource_from_callback(
                ResourceSource::System(self.clone()),
                resource_id,
                success == 0,
                state,
                &error,
            )
        })
    }

    /// Resources.obtainTypedArray/getResourceId projection without eagerly reading strings.
    /// The original second read can return length -1, distinct from a missing array at sizing.
    pub fn resource_array_ids(&self, id: u32) -> Result<(i32, Vec<ResourceArrayId>), PackageResourcesError> {
        let size = self.with_manager(|manager| {
            // SAFETY: Borrowed original configured manager; no pointer escapes the call.
            Ok(unsafe { native_resource_manager_array_size(manager, id) })
        })?;
        if size < 0 {
            return Err(PackageResourcesError::Bridge(format!(
                "Array resource ID #0x{id:x}"
            )));
        }
        self.with_manager(|manager| {
            let mut ids = Vec::<(u32,i32,u8,u32)>::with_capacity(size as usize);
            unsafe extern "C" fn collect(context: *mut c_void, id: u32,cookie:i32,kind:u8,data:u32) {
                (*context.cast::<Vec<(u32,i32,u8,u32)>>()).push((id,cookie,kind,data));
            }
            // SAFETY: Original native bag/reference resolution borrows manager and collector.
            let length = unsafe {
                native_resource_manager_array_ids(
                    manager,
                    id,
                    collect,
                    (&mut ids as *mut Vec<(u32,i32,u8,u32)>).cast(),
                )
            };
            // NativeGetResourceArray returns -1 after resolution failure; Zygote's i<N loop
            // then consumes no prefix. It still reports -1 and proceeds to its next array.
            if length < 0 {
                ids.clear();
            }
            Ok((length, ids.into_iter().map(|(id,cookie,kind,data)|ResourceArrayId{
                source:self.clone(),id,cookie,kind,data}).collect()))
        })
    }

    /// Resources.getInteger through the common ResourcesImpl reader.
    pub fn integer(&self, id: u32) -> Result<i32, PackageResourcesError> {
        ResourceAssets::from(self.clone()).integer(id)
    }
    /// Resources.getString through the common ResourcesImpl reader.
    pub fn string(&self, id: u32) -> Result<String, PackageResourcesError> {
        ResourceAssets::from(self.clone()).string(id)
    }
    /// Resources.getBoolean through the common ResourcesImpl reader.
    pub fn boolean(&self, id: u32) -> Result<bool, PackageResourcesError> {
        ResourceAssets::from(self.clone()).boolean(id)
    }
    /// Resources.getStringArray through the common ResourcesImpl reader.
    pub fn string_array(&self, id: u32) -> Result<Vec<Option<String>>, PackageResourcesError> {
        ResourceAssets::from(self.clone()).string_array(id)
    }
    /// Ordered bag values retain this original ResourcesImpl.
    pub fn resource_array(&self, id: u32) -> Result<Vec<ResolvedResourceValue>, PackageResourcesError> {
        ResourceAssets::from(self.clone()).resource_array(id)
    }

    pub(super) fn read_asset(
        &self,
        cookie: i32,
        path: &str,
    ) -> Result<Vec<u8>, PackageResourcesError> {
        let path = CString::new(path).map_err(|_| {
            PackageResourcesError::InvalidFacts("resource path contains NUL".to_owned())
        })?;
        self.with_manager(|manager| {
            let mut state = BytesCallbackState::default();
            let mut error = [0 as c_char; 512];
            // SAFETY: Asset and callback data are borrowed only inside this manager-lock scope.
            let success = unsafe {
                native_resource_manager_read_asset(
                    manager,
                    cookie,
                    path.as_ptr(),
                    asset_bytes_callback,
                    (&mut state as *mut BytesCallbackState).cast(),
                    error.as_mut_ptr(),
                    error.len(),
                )
            };
            if let Some(cause) = state.error {
                return Err(PackageResourcesError::Bridge(cause));
            }
            if !success {
                return Err(package_bridge_error(&error));
            }
            state.bytes.ok_or_else(|| {
                PackageResourcesError::Bridge("resource asset returned no bytes".to_owned())
            })
        })
    }

    fn read_string(&self, cookie: i32, index: u32) -> Result<String, PackageResourcesError> {
        self.with_manager(|manager| {
            let mut state = StringCallbackState::default();
            let mut error = [0 as c_char; 512];
            // SAFETY: The collector copies the pooled string while the manager is retained.
            let success = unsafe {
                native_resource_manager_get_string(
                    manager,
                    cookie,
                    index,
                    string_callback,
                    (&mut state as *mut StringCallbackState).cast(),
                    error.as_mut_ptr(),
                    error.len(),
                )
            };
            if let Some(cause) = state.error {
                return Err(PackageResourcesError::Bridge(cause));
            }
            if !success {
                return Err(package_bridge_error(&error));
            }
            state.value.ok_or_else(|| {
                PackageResourcesError::Bridge("resource string returned no value".to_owned())
            })
        })
    }

    pub(super) fn open_xml(
        &self,
        cookie: i32,
        path: &str,
        resource_id: u32,
    ) -> Result<CompiledResourceXml, PackageResourcesError> {
        #[cfg(native_framework_libcore)]
        let native = crate::native_system_resources::open_system_xml_parser(cookie, path, resource_id)?;
        #[cfg(not(native_framework_libcore))]
        let native = self.open_foreign_xml(cookie, path, resource_id)?;
        Ok(CompiledResourceXml {
            source: ResourceSource::System(self.clone()),
            native,
            depth: 0,
            decrease_depth: false,
            depth_valid: true,
        })
    }

    #[cfg(not(native_framework_libcore))]
    fn open_foreign_xml(
        &self, cookie: i32, path: &str, resource_id: u32,
    ) -> Result<XmlParserHandle, PackageResourcesError> {
        let path = CString::new(path).map_err(|_| {
            PackageResourcesError::InvalidFacts("resource XML path contains NUL".to_owned())
        })?;
        let mut error = [0 as c_char; 512];
        let mut failure_kind = 0;
        let mut file_failure = None;
        let mut original = std::ptr::null_mut();
        unsafe extern "C" fn receive_file_message(context: *mut c_void,
            text: *const u8, length: usize, trace: *mut c_void) {
            let bytes = std::slice::from_raw_parts(text, length);
            *context.cast::<Option<XmlFileNotFound>>() = Some(
                XmlFileNotFound::from_transferred_trace(
                    std::str::from_utf8(bytes).expect("Resources owner UTF-8").to_owned(), trace));
        }
        // SAFETY: The ResourcesImpl entry returns an owned parser retaining the cached block.
        // No AssetManager lock is held here: a cache miss acquires it inside the owner.
        let xml = unsafe {
            (self.ops.xml_reader)(
                cookie,
                path.as_ptr(),
                resource_id,
                error.as_mut_ptr(),
                error.len(),
                &mut failure_kind,
                (&mut file_failure as *mut Option<XmlFileNotFound>).cast(),
                receive_file_message,
                &mut original,
            )
        };
        if !original.is_null() { return Err(callback_failure(original)); }
        let native = NonNull::new(xml.cast::<NativeCompiledXml>())
            .ok_or_else(|| match failure_kind {
                1 => file_failure.filter(|failure: &XmlFileNotFound| !failure.message.is_empty())
                    .map(PackageResourcesError::XmlFileNotFound)
                    .unwrap_or_else(|| PackageResourcesError::Bridge(
                        "system XML file open failure omitted its message".to_owned())),
                _ => package_bridge_error(&error),
            })?;
        Ok(XmlParserHandle(native))
    }

    /// AssetManager.openXmlBlockAsset for ResourcesImpl's cache-miss path only.
    pub fn open_xml_block(
        &self,
        cookie: i32,
        path: &str,
    ) -> Result<ResourceXmlBlock, PackageResourcesError> {
        let path = CString::new(path).map_err(|_| {
            PackageResourcesError::InvalidFacts("resource XML path contains NUL".to_owned())
        })?;
        self.with_manager(|manager| {
            let mut error = [0 as c_char; 512];
            let mut failure_kind = 0;
            // SAFETY: The bridge copies XML bytes and retains the original graph/ref table.
            let block = unsafe {
                native_resource_manager_open_system_xml_block(
                    manager,
                    self.framework.native.0.as_ptr(),
                    cookie,
                    path.as_ptr(),
                    error.as_mut_ptr(),
                    error.len(),
                    &mut failure_kind,
                )
            };
            NonNull::new(block)
                .map(ResourceXmlBlock)
                .ok_or_else(|| match failure_kind {
                    1 => PackageResourcesError::XmlFileNotFound(XmlFileNotFound::new(
                        path.to_string_lossy().into_owned())),
                    2 => PackageResourcesError::XmlFileNotFound(XmlFileNotFound::new(
                        "File not fully present due to incremental installation".to_owned())),
                    3 => PackageResourcesError::XmlFileNotFound(XmlFileNotFound::new(
                        "Corrupt XML binary file".to_owned())),
                    _ => package_bridge_error(&error),
                })
        })
    }
}

impl CompiledResourceXml {
    /// Resources.obtainAttributes: retrieve XML attributes without creating or applying a Theme.
    pub fn unthemed_attributes(
        &mut self,
        attributes: &[u32],
    ) -> Result<Vec<StyledResourceValue>, PackageResourcesError> {
        self.unthemed_attributes_for(&ResourceAssets { source: self.source.clone() }, attributes)
    }

    /// Resources.obtainAttributes uses its actual receiver's AssetManager, which may
    /// differ from the Resources that opened this same live XML parser.
    pub fn unthemed_attributes_for(&mut self, assets: &ResourceAssets,
        attributes: &[u32]) -> Result<Vec<StyledResourceValue>, PackageResourcesError> {
        let empty = NativeStyledResourceValue {
            data_type: 0,
            data: 0,
            cookie: u32::MAX,
            resource_id: 0,
            changing_configurations: 0,
            density: 0,
            source_resource_id: 0,
        };
        let mut values = vec![empty; attributes.len()];
        let mut error = [0 as c_char; 512];
        match &assets.source {
            ResourceSource::System(system) => system.with_manager(|manager| {
                // SAFETY: The cursor is exclusively borrowed; output buffers span the request count.
                if unsafe {
                    native_resource_manager_retrieve_attributes(
                        manager,
                        self.native.0.as_ptr(),
                        attributes.as_ptr(),
                        attributes.len(),
                        values.as_mut_ptr(),
                        error.as_mut_ptr(),
                        error.len(),
                    )
                } {
                    Ok(())
                } else {
                    Err(package_bridge_error(&error))
                }
            })?,
            ResourceSource::Package(package) => {
                let _asset_monitor = package.java_monitor.lock();
                let manager = package.native.lock().map_err(|_| {
                    PackageResourcesError::Stale("package AssetManager lock poisoned".to_owned())
                })?;
                // SAFETY: The original package manager lock protects AttributeResolution caches.
                let success = unsafe {
                    native_package_resources_retrieve_attributes(
                        manager.0.as_ptr(),
                        self.native.0.as_ptr(),
                        attributes.as_ptr(),
                        attributes.len(),
                        values.as_mut_ptr(),
                        error.as_mut_ptr(),
                        error.len(),
                    )
                };
                drop(manager);
                if !success {
                    return Err(package_bridge_error(&error));
                }
            }
        }
        // RetrieveAttributes reads getAttributeCount at the current cursor; outside a
        // START_TAG it returns only undefined rows. Do not demand raw START_TAG
        // attributes before that original call. Existing selected XML strings alone
        // need the parser's pool projection after resolution, not unrelated values.
        let raw = if values.iter().any(|value|
            value.data_type as u8 == RESOURCE_VALUE_TYPE_STRING && (value.cookie as i32) < 0) {
            self.attributes()?
        } else { Vec::new() };
        values
            .into_iter()
            .zip(attributes.iter().copied())
            .map(|(value, attribute_id)| {
                let cookie = value.cookie as i32;
                let data_type = value.data_type as u8;
                // String lookup occurs after releasing the AttributeResolution manager lock.
                let string_value = if data_type == RESOURCE_VALUE_TYPE_STRING && cookie >= 0 {
                    Some(match &assets.source {
                        ResourceSource::System(system) => system.read_string(cookie, value.data)?,
                        ResourceSource::Package(package) => {
                            read_string_from_generation(package, cookie, value.data)?
                        }
                    })
                } else if data_type == RESOURCE_VALUE_TYPE_STRING {
                    raw.iter()
                        .find(|value| value.name_resource_id == attribute_id)
                        .and_then(|value| value.string_value.clone())
                } else {
                    None
                };
                Ok(StyledResourceValue {
                    source: assets.source.clone(),
                    attribute_id,
                    cookie,
                    data_type,
                    data: value.data,
                    resource_id: value.resource_id,
                    changing_configurations: value.changing_configurations,
                    density: value.density as u16,
                    source_resource_id: value.source_resource_id,
                    string_value,
                })
            })
            .collect()
    }
}

impl ResourceAssets {
    /// Original AssetManager Java monitor around a complete value read, including
    /// its subsequent StringBlock call. The native-pointer field loan is acquired
    /// only by the nested native operation, not held across that callback.
    pub fn with_asset_monitor<R>(&self, read: impl FnOnce() -> R)
        -> Result<R, PackageResourcesError> {
        let monitor = self.java_monitor()?;
        let _monitor = monitor.lock();
        Ok(read())
    }

    /// Executes getResourceText under the SAME AssetManager's original Java
    /// monitor, without holding the separate native-pointer borrowing mutex
    /// over StringBlock callbacks. A recursive Resources read may mutate mValue.
    pub fn with_text_value<R>(&self, read: impl FnOnce(&AssetManagerValue) -> R)
        -> Result<R, PackageResourcesError> {
        let (monitor, value) = match &self.source {
            ResourceSource::System(system) => (
                system.java_monitor.as_ref().ok_or_else(|| PackageResourcesError::Bridge(
                    "system AssetManager monitor was not issued by its owner".to_owned()))?,
                system.text_value.as_ref().ok_or_else(|| PackageResourcesError::Bridge(
                    "system AssetManager.mValue was not issued by its owner".to_owned()))?),
            ResourceSource::Package(package) => (&package.java_monitor, &package.text_value),
        };
        let _monitor = monitor.lock();
        Ok(read(value))
    }
    /// Original AssetManager size/UI-mode query on this same live manager, with system
    /// packages excluded and mipmap retained. None is its genuine native null result.
    pub fn size_configurations(&self) -> Result<Option<Vec<[i32; 5]>>, PackageResourcesError> {
        #[repr(C)]
        struct Fields { smallest: i32, width: i32, height: i32, layout: i32, ui: i32 }
        extern "C" {
            fn native_resource_manager_size_configurations(manager: *const c_void,
                receive: unsafe extern "C" fn(*mut c_void, *const Fields), context: *mut c_void) -> bool;
        }
        // ABI-INTEROP: GetSizeAndUiModeConfigurations, NativeGetSizeConfigurations
        // Synchronous CPP field transfer replaces the original Configuration JNI writes.
        unsafe extern "C" fn receive(context: *mut c_void, fields: *const Fields) {
            let fields = &*fields;
            (*context.cast::<Vec<[i32; 5]>>()).push([
                fields.smallest, fields.width, fields.height, fields.layout, fields.ui]);
        }
        unsafe { self.with_live_asset_manager(|manager| {
            let mut values = Vec::new();
            let present = native_resource_manager_size_configurations(manager, receive,
                (&mut values as *mut Vec<[i32; 5]>).cast());
            Ok(if present { Some(values) } else { None })
        }) }
    }

    /// Resources.getResourcePackageName against this exact configured AssetManager.
    pub fn resource_package_name(&self, id: u32) -> Result<Vec<u16>, PackageResourcesError> {
        self.resource_name_component(id, native_resource_manager_resource_package_name)
    }
    /// Resources.getResourceTypeName, retaining the original string-pool UTF-16.
    pub fn resource_type_name(&self, id: u32) -> Result<Vec<u16>, PackageResourcesError> {
        self.resource_name_component(id, native_resource_manager_resource_type_name)
    }
    /// Resources.getResourceEntryName, without formatting or splitting a qualified name.
    pub fn resource_entry_name(&self, id: u32) -> Result<Vec<u16>, PackageResourcesError> {
        self.resource_name_component(id, native_resource_manager_resource_entry_name)
    }
    fn resource_name_component(&self, id: u32,
        read: unsafe extern "C" fn(*const c_void, u32,
            unsafe extern "C" fn(*mut c_void, *const u16, usize), *mut c_void) -> i32)
        -> Result<Vec<u16>, PackageResourcesError> {
        // ABI-INTEROP: NativeGetResourcePackageName, NativeGetResourceTypeName, NativeGetResourceEntryName
        unsafe extern "C" fn receive(context: *mut c_void, units: *const u16, len: usize) {
            let value = if len == 0 { Vec::new() } else {
                std::slice::from_raw_parts(units, len).to_vec()
            };
            *context.cast::<Option<Vec<u16>>>() = Some(value);
        }
        unsafe { self.with_live_asset_manager(|manager| {
            let mut value = None;
            match read(manager, id, receive, (&mut value as *mut Option<Vec<u16>>).cast()) {
                0 => value.ok_or_else(|| PackageResourcesError::Bridge(
                    "resource name component callback did not supply its value".to_owned())),
                1 => Err(PackageResourcesError::NotFound(
                    format!("Unable to find resource ID #0x{id:x}"))),
                _ => Err(PackageResourcesError::Bridge(
                    "invalid resource name component borrowing arguments".to_owned())),
            }
        }) }
    }

    /// Resources.getResourceName against this exact retained, configured AssetManager.
    pub fn resource_name(&self, id: u32) -> Result<String, PackageResourcesError> {
        // getResourceName reads names, not values or aliases. A valid manager/callback
        // leaves GetResourceName's absent-name branch as the only unreported failure.
        unsafe { self.with_live_asset_manager(|manager| {
            let mut state = StringCallbackState::default();
            let mut error = [0 as c_char; 512];
            let success = native_resource_manager_resource_name(manager, id, string_callback,
                (&mut state as *mut StringCallbackState).cast(), error.as_mut_ptr(), error.len());
            if let Some(error) = state.error { return Err(PackageResourcesError::Bridge(error)); }
            if !success {
                return Err(PackageResourcesError::NotFound(format!("Unable to find resource ID #0x{id:x}")));
            }
            state.value.ok_or_else(|| PackageResourcesError::Bridge("resource name missing".to_owned()))
        }) }
    }

    /// Named ResourcesImpl lookup against this exact configured AssetManager2. The caller
    /// supplies a resource name, not Resources.getIdentifier's numeric-string overload.
    pub fn named_identifier(&self, name: &str, kind: &str, package: &str)
        -> Result<u32, PackageResourcesError> {
        extern "C" {
            fn native_resource_manager_named_identifier(manager: *const c_void,
                name: *const c_char, kind: *const c_char, package: *const c_char) -> u32;
        }
        let text = |value: &str| CString::new(value)
            .map_err(|e| PackageResourcesError::InvalidFacts(e.to_string()));
        let (name, kind, package) = (text(name)?, text(kind)?, text(package)?);
        self.with_manager(|manager| Ok(unsafe { native_resource_manager_named_identifier(
            manager, name.as_ptr(), kind.as_ptr(), package.as_ptr()) }))
    }

    /// Original AssetManager.getResourceIdentifier UTF-16 input. Its existing
    /// JNI language boundary used ScopedUtfChars (modified UTF-8), not Rust's
    /// scalar-only String or a CString which rejects an original NUL unit.
    /// ResourcesImpl's earlier Integer.parseInt belongs to its actual caller.
    pub fn named_identifier_units(&self, name: &[u16], kind: &[u16], package: &[u16])
        -> Result<u32, PackageResourcesError> {
        fn text(value: &[u16]) -> Result<CString, PackageResourcesError> {
            let mut bytes = Vec::new();
            let capacity = value.len().checked_mul(3).and_then(|size| size.checked_add(1))
                .ok_or_else(|| original_failure(native_throwable_sdk::out_of_memory_failure()))?;
            bytes.try_reserve_exact(capacity)
                .map_err(|_| original_failure(native_throwable_sdk::out_of_memory_failure()))?;
            for &unit in value {
                match unit {
                    1..=0x7f => bytes.push(unit as u8),
                    0..=0x7ff => {
                        bytes.push((0xc0 | (unit >> 6)) as u8);
                        bytes.push((0x80 | (unit & 0x3f)) as u8);
                    }
                    _ => {
                        bytes.push((0xe0 | (unit >> 12)) as u8);
                        bytes.push((0x80 | ((unit >> 6) & 0x3f)) as u8);
                        bytes.push((0x80 | (unit & 0x3f)) as u8);
                    }
                }
            }
            bytes.push(0);
            // SAFETY: Every zero UTF-16 unit was encoded as c0 80; only the
            // just-appended final byte is zero. Surrogates remain three bytes.
            Ok(unsafe { CString::from_vec_with_nul_unchecked(bytes) })
        }
        extern "C" {
            fn native_resource_manager_named_identifier(manager: *const c_void,
                name: *const c_char, kind: *const c_char, package: *const c_char) -> u32;
        }
        let name = text(name)?;
        let kind = text(kind)?;
        let package = text(package)?;
        self.with_manager(|manager| Ok(unsafe { native_resource_manager_named_identifier(
            manager, name.as_ptr(), kind.as_ptr(), package.as_ptr()) }))
    }

    /// Same original AssetManager.mApkAssets field, if this language projection
    /// was issued with its logical array. No APK/pool-address registry lookup.
    pub fn apk_assets(&self) -> Option<ApkAssetsArrayReference> {
        match &self.source {
            ResourceSource::System(system) => system.framework.apk_assets(),
            ResourceSource::Package(package) => package.apk_assets.clone(),
        }
    }

    /// Borrows this exact live AssetManager under its original lock, without an isUpToDate
    /// eligibility check. Theme operations may still use assets retained before a file update.
    /// # Safety
    /// The callback must not retain the borrowed manager pointer. Native objects created with
    /// it must retain this ResourceAssets until they are destroyed or rebound to another owner.
    pub unsafe fn with_live_asset_manager<T>(&self,
        read: impl FnOnce(*mut c_void) -> Result<T, PackageResourcesError>)
        -> Result<T, PackageResourcesError> {
        match &self.source {
            ResourceSource::System(system) => system.with_manager(read),
            ResourceSource::Package(package) => {
                extern "C" {
                    fn native_package_resources_borrow_manager(resources: *mut NativePackageResources) -> *mut c_void;
                }
                let _monitor = package.java_monitor.lock();
                let native = package.native.lock().map_err(|_| {
                    PackageResourcesError::Stale("package AssetManager lock poisoned".to_owned())
                })?;
                read(native_package_resources_borrow_manager(native.0.as_ptr()))
            }
        }
    }

    /// AssetManager.getLocales on this retained manager, without a freshness
    /// check or a second asset graph. NativeGetLocales excludes no system assets
    /// and merges equivalent language codes in the mature C++ owner's set.
    pub fn locales(&self) -> Result<Vec<Vec<u16>>, PackageResourcesError> {
        extern "C" {
            fn native_resource_manager_locales(manager: *const c_void,
                receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), output: *mut c_void);
        }
        // ABI-INTEROP: NativeGetLocales
        unsafe extern "C" fn receive(output: *mut c_void, text: *const u16, length: usize) {
            (*output.cast::<Vec<Vec<u16>>>()).push(if length == 0 { Vec::new() }
                else { std::slice::from_raw_parts(text, length).to_vec() });
        }
        // SAFETY: the exact Java AssetManager monitor precedes its native manager
        // lock; this callback only copies String units and cannot retain/reenter.
        unsafe { self.with_theme_diagnostic_manager(|manager| {
            let mut values: Vec<Vec<u16>> = Vec::new();
            native_resource_manager_locales(manager, receive,
                (&mut values as *mut Vec<Vec<u16>>).cast());
            Ok(values)
        }) }
    }

    /// Original AssetManager name/parent reads in Theme.toString/getTheme acquire the
    /// Java AssetManager monitor before borrowing its native manager. Unlike a Theme
    /// operation, this read does not already run inside AssetManager.applyThemeStyle.
    /// # Safety
    /// The synchronous callback may not retain the borrowed manager pointer.
    pub unsafe fn with_theme_diagnostic_manager<T>(&self,
        read: impl FnOnce(*mut c_void) -> Result<T, PackageResourcesError>)
        -> Result<T, PackageResourcesError> {
        self.with_asset_manager_monitor(read)
    }

    /// Original AssetManager entry monitor, then its native manager borrow.
    /// Unlike a Theme operation this entry has not already acquired mLock.
    /// # Safety
    /// The synchronous callback cannot retain the borrowed native manager.
    pub unsafe fn with_asset_manager_monitor<T>(&self,
        read: impl FnOnce(*mut c_void) -> Result<T, PackageResourcesError>)
        -> Result<T, PackageResourcesError> {
        match &self.source {
            ResourceSource::System(system) => {
                let monitor = self.java_monitor()?;
                let _java = monitor.lock();
                system.with_manager(read)
            }
            ResourceSource::Package(_) => self.with_live_asset_manager(read),
        }
    }

    /// AssetManager.setThemeTo first locks destination.this then source.this. Only inside
    /// those Java-equivalent monitors does NativeThemeCopy borrow source then different
    /// destination native managers. Monitor identity comes from the original manager's one
    /// shared allocation; matching callback addresses or framework graph handles are not
    /// object identity. A same-manager copy enters each layer once.
    /// # Safety
    /// Neither pointer may escape this call. Both ResourceAssets remain retained throughout
    /// the read, and the caller must retain the two native Themes they originally created.
    pub unsafe fn with_theme_copy_managers<T>(&self, source: &Self,
        read: impl FnOnce(*mut c_void, *mut c_void) -> Result<T, PackageResourcesError>)
        -> Result<T, PackageResourcesError> {
        let destination_monitor = self.java_monitor()?;
        let source_monitor = source.java_monitor()?;
        let _destination_java = destination_monitor.lock();
        let same = Arc::ptr_eq(&destination_monitor, &source_monitor);
        let _source_java = if same { None } else { Some(source_monitor.lock()) };
        source.with_live_asset_manager(|source_manager| {
            if same { read(source_manager, source_manager) }
            else { self.with_live_asset_manager(|destination_manager|
                read(destination_manager, source_manager)) }
        })
    }

    fn java_monitor(&self)
        -> Result<Arc<parking_lot::ReentrantMutex<()>>, PackageResourcesError> {
        match &self.source {
            ResourceSource::Package(package) => Ok(package.java_monitor.clone()),
            ResourceSource::System(system) => system.java_monitor.clone().ok_or_else(||
                PackageResourcesError::Bridge(
                    "Theme copy lacks its original system AssetManager monitor".to_owned())),
        }
    }

    fn with_manager<T>(&self, read: impl FnOnce(*mut c_void) -> Result<T, PackageResourcesError>)
        -> Result<T, PackageResourcesError>
    {
        // SAFETY: All ordinary-read callbacks borrow the manager synchronously. The
        // shared live borrow retains its owner and original monitor/native lock order.
        // ResourcesManager, rather than each read, checks cache freshness.
        unsafe { self.with_live_asset_manager(read) }
    }

    /// Original AssetManager.getResourceArraySize, separate from the subsequent array read.
    pub fn resource_array_size(&self, id: u32) -> Result<i32, PackageResourcesError> {
        // A retained AssetManager remains readable after ResourcesManager replaces an impl;
        // isUpToDate is a cache-reuse criterion, not an AssetManager.getResourceArraySize gate.
        unsafe { self.with_live_asset_manager(|manager| Ok(native_resource_manager_array_size(manager, id))) }
    }

    /// Reads the ordered TypedArray values from the original resource bag, including null entries.
    /// Prefer resource_array_ids when the consumer only calls TypedArray.getResourceId.
    pub fn resource_array(
        &self,
        resource_id: u32,
    ) -> Result<Vec<ResolvedResourceValue>, PackageResourcesError> {
        self.with_manager(|manager| {
            #[derive(Default)]
            struct Values {
                values: Vec<NativeResourceValueData>,
                error: Option<String>,
            }
            unsafe extern "C" fn collect(
                context: *mut c_void,
                cookie: i32,
                data_type: u8,
                data: u32,
                resource_id: u32,
                configurations: u32,
                density: u16,
                string: *const c_char,
            ) -> bool {
                let state = &mut *context.cast::<Values>();
                let mut one = ResourceValueCallbackState::default();
                if !resource_value_callback(
                    (&mut one as *mut ResourceValueCallbackState).cast(),
                    cookie,
                    data_type,
                    data,
                    resource_id,
                    configurations,
                    density,
                    string,
                ) {
                    state.error = one.error;
                    return false;
                }
                if let Some(value) = one.value {
                    state.values.push(value);
                    true
                } else {
                    false
                }
            }
            let mut state = Values::default();
            let mut error = [0 as c_char; 512];
            // SAFETY: Manager and collector storage outlive the complete bag iteration.
            let success = unsafe {
                native_resource_manager_get_array(
                    manager,
                    resource_id,
                    collect,
                    (&mut state as *mut Values).cast(),
                    error.as_mut_ptr(),
                    error.len(),
                )
            };
            if let Some(cause) = state.error {
                return Err(PackageResourcesError::Bridge(cause));
            }
            if !success {
                return Err(package_bridge_error(&error));
            }
            Ok(state
                .values
                .into_iter()
                .map(|value| ResolvedResourceValue {
                    source: self.source.clone(),
                    requested_resource_id: value.resolved_resource_id,
                    value: Arc::new(value),
                })
                .collect())
        })
    }

    /// Resources.getFloat accepts TYPE_FLOAT only, without TypedArray numeric coercion.
    pub fn float(&self, id: u32) -> Result<f32, PackageResourcesError> {
        let value = self.resolve_resource(id, 0, true)?;
        if value.data_type() == 0x04 { return Ok(f32::from_bits(value.data())); }
        Err(PackageResourcesError::NotFound(format!("Resource ID #0x{id:x} type #0x{:x} is not valid", value.data_type())))
    }

    /// Resources.getValue(resolveRefs=true), followed by a caller's TYPE_FLOAT test.
    /// Unlike getFloat, a resolved non-float is NaN; a missing resource still throws.
    pub fn typed_float_or_nan(&self, id: u32) -> Result<f32, PackageResourcesError> {
        let value = self.resolve_resource(id, 0, true)?;
        Ok(if value.data_type() == 0x04 { f32::from_bits(value.data()) } else { f32::NAN })
    }

    /// Original one-call AssetManager int-array read, retaining zero for non-integral entries.
    pub fn int_array(&self, id: u32) -> Result<Vec<i32>, PackageResourcesError> {
        extern "C" { fn native_resource_manager_int_array(manager: *const c_void, id: u32,
            append: unsafe extern "C" fn(*mut c_void, i32), context: *mut c_void) -> bool; }
        unsafe extern "C" fn append(context: *mut c_void, value: i32) {
            (*context.cast::<Vec<i32>>()).push(value);
        }
        self.with_manager(|manager| {
            let mut values = Vec::new();
            if unsafe { native_resource_manager_int_array(manager, id, append, (&mut values as *mut Vec<i32>).cast()) } {
                Ok(values)
            } else { Err(PackageResourcesError::NotFound(format!("Int array resource ID #0x{id:x}"))) }
        })
    }

    /// Resources.getInteger accepts every integral type and preserves the signed payload.
    pub fn integer(&self, id: u32) -> Result<i32, PackageResourcesError> {
        let value = self.resolve_resource(id, 0, true)?;
        if (0x10..=0x1f).contains(&value.data_type()) {
            return Ok(value.data() as i32);
        }
        Err(PackageResourcesError::NotFound(format!(
            "Resource ID #0x{id:x} type #0x{:x} is not valid",
            value.data_type()
        )))
    }

    /// Resources.getString uses AssetManager.getResourceText/TypedValue coercion. Empty
    /// strings remain present; neither a missing value nor an unsupported type is a default.
    pub fn string(&self, id: u32) -> Result<String, PackageResourcesError> {
        let value = self.resolve_resource(id, 0, true).map_err(|error| match error {
            PackageResourcesError::NotFound(_) => PackageResourcesError::NotFound(format!("String resource ID #0x{id:x}")),
            error => error,
        })?;
        let text = if value.data_type() == 0x03 {
            value.string_value().map(str::to_owned)
        } else {
            typed_value::coerce_to_string(value.data_type(), value.data()).map_err(|error|
                PackageResourcesError::Bridge(format!("TypedValue string coercion: {error:?}")))?
        };
        text.ok_or_else(|| PackageResourcesError::NotFound(format!("String resource ID #0x{id:x}")))
    }

    /// Resources.getBoolean accepts the full integral type range, not just TYPE_INT_BOOLEAN.
    pub fn boolean(&self, id: u32) -> Result<bool, PackageResourcesError> {
        self.integer(id).map(|value| value != 0)
    }

    /// Resources.getStringArray preserves ordered null elements for non-string bag entries.
    pub fn string_array(&self, id: u32) -> Result<Vec<Option<String>>, PackageResourcesError> {
        self.resource_array(id).map(|values| {
            values
                .into_iter()
                .map(|value| {
                    if value.data_type() == 3 {
                        value.string_value().map(str::to_owned)
                    } else {
                        None
                    }
                })
                .collect()
        })
    }
    /// Resources.getFraction accepts only TYPE_FRACTION, using the shared TypedValue operation.
    pub fn fraction(&self, id: u32, base: i32, parent_base: i32)
        -> Result<f32, PackageResourcesError>
    {
        let value = self.resolve_resource(id, 0, true)?;
        if value.data_type() != 6 {
            return Err(PackageResourcesError::NotFound(format!(
                "Resource ID #0x{id:x} type #0x{:x} is not valid", value.data_type())));
        }
        Ok(typed_value::complex_to_fraction(value.data(), base as f32, parent_base as f32))
    }
}
