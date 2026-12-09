// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The reached default `new ApplicationInfo()` value used by Task.Builder.
#![deny(warnings)]
#![deny(missing_docs)]

/// Original PackageItemInfo fields carried with AMS's SAME ApplicationInfo/ProcessRecord.
/// They contain no Package lookup, process identity, flags authority or resource cache.
#[derive(Clone, Debug, Default)]
pub struct ApplicationLabelFields {
    /// Original nullable inherited name.
    pub name: Option<Vec<u16>>,
    /// Original nullable packageName, distinct from ProcessRecord.processName.
    pub package_name: Option<Vec<u16>>,
    /// Original ApplicationInfo.processName, distinct from a chosen ProcessRecord name.
    pub process_name: Option<Vec<u16>>,
    /// Original inherited labelRes.
    pub label_resource_id: i32,
    /// Original nullable nonLocalizedLabel text.
    pub non_localized_label: Option<Vec<u16>>,
    /// Resource fields of this SAME Package-generated ApplicationInfo.
    #[cfg(target_os = "android")]
    pub resources: Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        NativeApplicationResources::NativeApplicationResources>,
}
impl PartialEq for ApplicationLabelFields {
    fn eq(&self, other: &Self) -> bool {
        let equal = self.name == other.name && self.package_name == other.package_name && self.process_name == other.process_name
            && self.label_resource_id == other.label_resource_id
            && self.non_localized_label == other.non_localized_label;
        if !equal { return false; }
        #[cfg(not(target_os = "android"))]
        { true }
        #[cfg(target_os = "android")]
        { match (&self.resources, &other.resources) {
                (None, None) => true,
                (Some(a), Some(b)) => a.packageName == b.packageName && a.uid == b.uid
                    && a.targetSdkVersion == b.targetSdkVersion
                    && a.requiresSmallestWidthDp == b.requiresSmallestWidthDp
                    && a.compatibleWidthLimitDp == b.compatibleWidthLimitDp
                    && a.largestWidthLimitDp == b.largestWidthLimitDp
                    && a.debuggable == b.debuggable
                    && a.packageGeneration == b.packageGeneration && a.dataDir == b.dataDir
                    && a.credentialProtectedDataDir == b.credentialProtectedDataDir
                    && a.deviceProtectedDataDir == b.deviceProtectedDataDir
                    && a.defaultToDeviceProtectedStorage == b.defaultToDeviceProtectedStorage
                    && a.baseResourcePath == b.baseResourcePath
                    && a.splitResourcePaths == b.splitResourcePaths
                    && a.sharedLibraryFiles == b.sharedLibraryFiles && a.overlayPaths == b.overlayPaths
                    && a.baseConfigurationSplits == b.baseConfigurationSplits,
                _ => false,
            } }
    }
}
impl Eq for ApplicationLabelFields {}

/// The same Framework `ApplicationInfo` instance retained inside its `ActivityInfo`.
/// Additional package metadata is admitted with its actual producer/consumer, rather than
/// copied from PackageManager into Task.
pub struct ApplicationInfo {
    create_timestamp: i64,
    #[cfg(target_os = "android")]
    package: once_cell::sync::OnceCell<GeneratedApplicationValue>,
}

#[cfg(target_os = "android")]
struct GeneratedApplicationValue {
    uid: i32,
    flags: i32,
    fields: GeneratedApplicationFields,
}

/// Fields of the SAME Package-generated ApplicationInfo transferred by its
/// original Parcelable/LauncherActivityInfoInternal result. They are not a
/// Package query cache or a second source of installed/visibility state.
#[cfg(target_os = "android")]
pub struct GeneratedApplicationFields {
    /// Original nullable PackageItemInfo.name of this same generated application.
    pub name: Option<Vec<u16>>,
    /// Original lossless PackageItemInfo.packageName String units.
    pub package_name: Vec<u16>,
    /// Original private ApplicationInfo flags from that generated value.
    pub private_flags: i32,
    /// Original target SDK, not the calling process target SDK.
    pub target_sdk_version: i32,
    /// Original ApplicationInfo enabled field from the same generated value.
    pub enabled: bool,
    /// Original ApplicationInfo.category when supplied by this Package result.
    pub category: i32,
    /// Original inherited label resource ID.
    pub label_resource_id: i32,
    /// Original nullable inherited nonlocalized label.
    pub non_localized_label: Option<Vec<u16>>,
    /// Original inherited icon resource ID.
    pub icon_resource_id: i32,
    /// Resource directories/overlays/splits from this SAME generated result.
    pub resources: Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        NativeApplicationResources::NativeApplicationResources>,
}

impl ApplicationInfo {
    /// Java constructor defaults all inherited fields and samples SystemClock.uptimeMillis.
    pub fn new() -> Self {
        Self {
            create_timestamp: native_handler_runtime::uptime_millis() as i64,
            #[cfg(target_os = "android")]
            package: once_cell::sync::OnceCell::new(),
        }
    }

    /// Application UID, zero for this constructor-created default object.
    pub fn uid(&self) -> i32 {
        #[cfg(target_os = "android")]
        if let Some(value) = self.package.get() { return value.uid; }
        0
    }

    /// Original public flags field, including suspended/system distinctions.
    pub fn flags(&self) -> i32 {
        #[cfg(target_os = "android")]
        if let Some(value) = self.package.get() { return value.flags; }
        0
    }

    /// Original ApplicationInfo.isInstantApp reads this same privateFlags value.
    #[cfg(target_os = "android")]
    pub fn is_instant_app(&self) -> bool {
        self.generated_fields().map_or(false, |fields| fields.private_flags & (1 << 7) != 0)
    }

    /// Constructs the original received ApplicationInfo from its generated
    /// values, retaining the producer's timestamp. Deserialization does not
    /// resample uptime or fetch a later Package/Resources snapshot.
    #[cfg(target_os = "android")]
    pub fn from_generated(uid: i32, flags: i32, create_timestamp: i64,
        fields: GeneratedApplicationFields) -> Self {
        Self { create_timestamp, package: once_cell::sync::OnceCell::with_value(
            GeneratedApplicationValue { uid, flags, fields }) }
    }

    /// Fills this same new ApplicationInfo during PackageInfoUtils generation.
    /// The creation timestamp was already sampled by the original constructor.
    /// Only Package's unpublished construction reference uses this operation;
    /// copies of ActivityInfo retain this allocation rather than constructing again.
    /// False identifies a duplicate Native construction protocol, not a Java field setter.
    #[cfg(target_os = "android")]
    pub fn initialize_generated(&self, uid: i32, flags: i32,
        fields: GeneratedApplicationFields) -> bool {
        self.package.set(GeneratedApplicationValue { uid, flags, fields }).is_ok()
    }

    /// Original per-object package fields. The existing default Task.Builder
    /// object has none of these generated values; it is not silently populated
    /// by a process-global or package-name lookup.
    #[cfg(target_os = "android")]
    pub fn generated_fields(&self) -> Option<&GeneratedApplicationFields> {
        self.package.get().map(|value| &value.fields)
    }

    /// `ApplicationInfo.isSystemApp()` checks the live FLAG_SYSTEM bit.
    pub fn is_system_app(&self) -> bool { self.flags() & 0x1 != 0 }

    /// The original constructor's uptime sample, retained for future parcel/debug consumers.
    pub fn create_timestamp(&self) -> i64 { self.create_timestamp }
}

impl Default for ApplicationInfo {
    fn default() -> Self { Self::new() }
}

/// Same-platform reference to the one original ApplicationInfo allocation.
/// Its Clone is ActivityInfo's shallow member copy, not ApplicationInfo(copy).
#[derive(Clone)]
pub struct ApplicationInfoReference(std::sync::Arc<ApplicationInfo>);
impl ApplicationInfoReference {
    /// Allocates the original new ApplicationInfo at the actual generation point.
    pub fn new() -> Self { Self(std::sync::Arc::new(ApplicationInfo::new())) }
    /// Borrows the same owner object, including its original construction timestamp.
    pub fn get(&self) -> &ApplicationInfo { &self.0 }
    /// Same actual Frame object recovered from an original member/Parcel class projection.
    pub fn from_existing(value: std::sync::Arc<ApplicationInfo>) -> Self { Self(value) }
    /// Retains the same member for the actual ANR/Parcel consumer.
    pub fn retain(&self) -> std::sync::Arc<ApplicationInfo> { self.0.clone() }

}
impl Default for ApplicationInfoReference { fn default() -> Self { Self::new() } }
impl PartialEq for ApplicationInfoReference {
    fn eq(&self, other: &Self) -> bool { std::sync::Arc::ptr_eq(&self.0, &other.0) }
}
impl Eq for ApplicationInfoReference {}
impl std::fmt::Debug for ApplicationInfoReference {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("ApplicationInfoReference").field("uid", &self.get().uid())
            .field("flags", &self.get().flags()).field("create_timestamp", &self.get().create_timestamp()).finish()
    }
}
