// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 ResolveInfo for services resolved by AccessibilityManagerService.
use super::{Result, bad_info, string, write, write_count};
use binder::binder_impl::BorrowedParcel;
use native_framework::{
    native_binder_death::{failure::status_to_callback_failure, proxy},
    native_bundle_object::BundleReference,
    native_package_client::ServiceResolveInfo,
    native_spannable::PlainText,
    native_text_utils::parcel::write_char_sequence,
};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
    NativeServiceMetaData::NativeServiceMetaData,
    NativeServiceSharedLibraries::NativeServiceSharedLibraries,
};

const RESOLVE_INFO: &str = "android.content.pm.ResolveInfo";
const VERSIONED_PACKAGE: &str = "android.content.pm.VersionedPackage";
const USER_CURRENT: i32 = -2;
const USER_NULL: i32 = -10_000;
const VALUE_INT_ARRAY: i32 = 18;

fn string8(parcel: &mut BorrowedParcel<'_>, value: Option<&str>) -> Result<()> {
    let value = value.map(|value| value.encode_utf16().collect::<Vec<_>>());
    proxy::write_string8_utf16(parcel, value.as_deref()).map_err(status_to_callback_failure)
}

fn strings8<T>(parcel: &mut BorrowedParcel<'_>, values: Option<&[T]>,
    value: impl Fn(&T) -> Option<&str>) -> Result<()> {
    let Some(values) = values else { return write(parcel, &-1i32); };
    write_count(parcel, values.len())?;
    for item in values { string8(parcel, value(item))?; }
    Ok(())
}

fn ints(parcel: &mut BorrowedParcel<'_>, values: &[i32]) -> Result<()> {
    for value in values { write(parcel, value)?; }
    Ok(())
}

fn label(parcel: &mut BorrowedParcel<'_>, value: Option<Vec<u16>>) -> Result<()> {
    let value = value.map(PlainText::from_owned);
    write_char_sequence(value.as_ref(), parcel, 0)
}

fn metadata<'a>(parcel: &mut BorrowedParcel<'_>, entries: impl Iterator<Item = &'a NativeServiceMetaData>,
    present: bool) -> Result<()> {
    if !present { return BundleReference::write_nullable(parcel, None); }
    let bundle = BundleReference::new();
    for entry in entries {
        let name = Some(entry.name.as_str());
        match entry.kind {
            0 => bundle.put_string(name, Some(&entry.text.encode_utf16().collect::<Vec<_>>()))?,
            1 => bundle.put_boolean(name, entry.bits != 0)?,
            2 | 4 => bundle.put_int(name, entry.bits as i32)?,
            3 => bundle.put_float(name, f32::from_bits(entry.bits as u32))?,
            _ => return Err(bad_info("Invalid Package metadata value")),
        }
    }
    BundleReference::write_nullable(parcel, Some(&bundle))
}

fn package_item<'a>(parcel: &mut BorrowedParcel<'_>, name: Option<&str>, package: &str,
    label_res: i32, non_localized_label: Option<Vec<u16>>, icon: i32, logo: i32, banner: i32,
    entries: impl Iterator<Item = &'a NativeServiceMetaData>, present: bool) -> Result<()> {
    string8(parcel, name)?;
    string8(parcel, Some(package))?;
    write(parcel, &label_res)?;
    label(parcel, non_localized_label)?;
    ints(parcel, &[icon, logo])?;
    metadata(parcel, entries, present)?;
    ints(parcel, &[banner, USER_NULL])
}

fn storage_uuid(volume: Option<&str>) -> Result<uuid::Uuid> {
    // StorageManager.convert preserves Android's named IDs and FAT-volume namespace.
    let value = match volume {
        None => "41217664-9172-527a-b3d5-edabb50a7d69",
        Some("primary_physical") => "0f95a519-dae7-5abf-9519-fbd6209e05fd",
        Some("system") => "5d258386-e60d-59e3-826d-0089cdd42cc0",
        Some(value) => value,
    };
    let fat = value.len() == 9 && value.as_bytes()[4] == b'-'
        && value.bytes().enumerate().all(|(i, byte)| i == 4 || byte.is_ascii_hexdigit());
    let uuid = if fat {
        uuid::Uuid::parse_str(&format!("fafafafa-fafa-5afa-8afa-fafa{}{}", &value[..4], &value[5..]))
    } else { uuid::Uuid::parse_str(value) };
    uuid.map_err(|_| bad_info("Invalid ApplicationInfo storage volume UUID"))
}

fn libraries(parcel: &mut BorrowedParcel<'_>, graph: &NativeServiceSharedLibraries,
    indices: &[i32]) -> Result<()> {
    write_count(parcel, indices.len())?;
    for &index in indices {
        let item = graph.entries.get(index as usize)
            .ok_or_else(|| bad_info("Invalid shared-library index"))?;
        write(parcel, &1i32)?; // typed list element
        string8(parcel, item.path.as_deref())?;
        string8(parcel, item.packageName.as_deref())?;
        write(parcel, &i32::from(item.codePaths.is_some()))?;
        if let Some(paths) = item.codePaths.as_deref() {
            strings8(parcel, Some(paths), |value| value.as_deref())?;
        }
        string8(parcel, Some(&item.name))?;
        write(parcel, &item.version)?;
        write(parcel, &item.libraryType)?;
        string(parcel, Some(&VERSIONED_PACKAGE.encode_utf16().collect::<Vec<_>>()))?;
        string8(parcel, Some(&item.declaringPackageName))?;
        write(parcel, &item.declaringPackageVersion)?;
        write(parcel, &-1i32)?; // registry entries have no dependent-packages query projection
        if let Some(dependencies) = &item.dependencies {
            libraries(parcel, graph, dependencies)?;
        } else {
            write(parcel, &-1i32)?;
        }
        write(parcel, &i32::from(item.nativeLibrary))?;
    }
    Ok(())
}

fn write_application(parcel: &mut BorrowedParcel<'_>, value: &ServiceResolveInfo) -> Result<()> {
    let app = &value.applicationDeclaration;
    let state = &value.applicationState;
    let paths = &value.applicationResources;

    // ApplicationInfo.CREATOR reads a squashing offset before PackageItemInfo.
    write(parcel, &0i32)?;
    package_item(parcel, app.className.as_deref(), &paths.packageName, app.labelResourceId,
        app.nonLocalizedLabel.as_ref().map(|label| label.encode_utf16().collect()),
        app.icon, app.logoResourceId, app.bannerResourceId,
        app.metadata.iter().flatten().flatten(), app.metadata.is_some())?;
    for text in [app.taskAffinity.as_deref(), app.permission.as_deref(), Some(app.processName.as_str()),
        app.className.as_deref()] {
        string8(parcel, text)?;
    }
    ints(parcel, &[app.theme, value.applicationFlags, state.privateFlags, state.privateFlagsExt,
        paths.requiresSmallestWidthDp, paths.compatibleWidthLimitDp, paths.largestWidthLimitDp])?;
    let (high, low) = storage_uuid(state.volumeUuid.as_deref())?.as_u64_pair();
    write(parcel, &1i32)?;
    write(parcel, &(high as i64))?;
    write(parcel, &(low as i64))?;
    for path in [&state.scanSourceDir, &state.scanPublicSourceDir, &paths.baseResourcePath,
        &paths.baseResourcePath] {
        string8(parcel, Some(path))?;
    }
    let splits = (!app.splitNames.is_empty()).then_some(app.splitNames.as_slice());
    let split_paths = splits.map(|_| paths.splitResourcePaths.as_slice());
    strings8(parcel, splits, |value| Some(value.as_str()))?;
    strings8(parcel, split_paths, |value| Some(value.as_str()))?;
    strings8(parcel, split_paths, |value| Some(value.as_str()))?;
    if app.splitDependencies.is_empty() {
        write(parcel, &-1i32)?;
    } else {
        write_count(parcel, app.splitDependencies.len())?;
        for split in &app.splitDependencies {
            ints(parcel, &[split.splitIndex, VALUE_INT_ARRAY])?;
            write_count(parcel, 1 + split.configurationIndices.len())?;
            write(parcel, &split.parentIndex)?;
            ints(parcel, &split.configurationIndices)?;
        }
    }
    string8(parcel, Some(&state.nativeLibraryDir))?;
    string8(parcel, state.secondaryNativeLibraryDir.as_deref())?;
    string8(parcel, Some(&state.nativeLibraryRootDir))?;
    write(parcel, &i32::from(state.nativeLibraryRootRequiresIsa))?;
    string8(parcel, state.primaryCpuAbi.as_deref())?;
    string8(parcel, state.secondaryCpuAbi.as_deref())?;
    strings8(parcel, state.resourceDirs.as_deref(), |value| value.as_deref())?;
    strings8(parcel, paths.overlayPaths.as_deref(), |value| value.as_deref())?;
    string8(parcel, state.seInfo.as_deref())?;
    string8(parcel, Some(&state.seInfoUser))?;
    strings8(parcel, (!paths.sharedLibraryFiles.is_empty()).then_some(paths.sharedLibraryFiles.as_slice()),
        |value| Some(value.as_str()))?;
    if let Some(graph) = &state.sharedLibraries {
        libraries(parcel, graph, &graph.roots)?;
    } else {
        write(parcel, &-1i32)?;
    }
    for path in [&paths.dataDir, &paths.deviceProtectedDataDir, &paths.credentialProtectedDataDir] {
        string8(parcel, path.as_deref())?;
    }
    ints(parcel, &[paths.uid, app.minSdkVersion, paths.targetSdkVersion])?;
    write(parcel, &app.longVersionCode)?;
    ints(parcel, &[i32::from(state.enabled), state.enabledSetting, app.installLocation])?;
    string8(parcel, app.manageSpaceActivityName.as_deref())?;
    string8(parcel, app.backupAgentName.as_deref())?;
    ints(parcel, &[app.descriptionResourceId, app.uiOptions, app.fullBackupContent,
        app.dataExtractionRulesResourceId, i32::from(app.crossProfile),
        app.networkSecurityConfigResourceId, state.category, app.targetSandboxVersion])?;
    string8(parcel, app.classLoaderName.as_deref())?;
    strings8(parcel, app.splitClassLoaderNames.as_deref(), |value| value.as_deref())?;
    write(parcel, &app.compileSdkVersion)?;
    string8(parcel, app.compileSdkVersionCodename.as_deref())?;
    string8(parcel, app.appComponentFactory.as_deref())?;
    const HIDDEN_API_ENFORCEMENT_DEFAULT: i32 = -1;
    ints(parcel, &[app.iconResourceId, app.roundIconResourceId, HIDDEN_API_ENFORCEMENT_DEFAULT,
        i32::from(state.hiddenUntilInstalled)])?;
    string8(parcel, app.zygotePreloadName.as_deref())?;
    // Parcelling.BuiltIn.ForBoolean uses +1 for null and -1 for true.
    ints(parcel, &[app.gwpAsanMode, app.memtagMode, app.nativeHeapZeroInitialized,
        -app.requestRawExternalStorageAccess])?;
    write(parcel, &state.createTimestamp)?;
    write_count(parcel, app.applicationClassesByProcess.len())?;
    for entry in &app.applicationClassesByProcess {
        string(parcel, Some(&entry.processName.encode_utf16().collect::<Vec<_>>()))?;
        string(parcel, Some(&entry.className.encode_utf16().collect::<Vec<_>>()))?;
    }
    write(parcel, &app.localeConfigResourceId)?;
    write_count(parcel, app.knownActivityEmbeddingCerts.len())?;
    for cert in &app.knownActivityEmbeddingCerts {
        string(parcel, Some(&cert.encode_utf16().collect::<Vec<_>>()))?;
    }
    Ok(())
}

pub(super) fn write_nullable(parcel: &mut BorrowedParcel<'_>, value: Option<&ServiceResolveInfo>) -> Result<()> {
    let Some(value) = value else { return string(parcel, None); };
    let service = &value.service;
    let matched = value.intentMatch.as_ref()
        .ok_or_else(|| bad_info("AccessibilityServiceInfo has no resolved service intent"))?;
    string(parcel, Some(&RESOLVE_INFO.encode_utf16().collect::<Vec<_>>()))?;
    write(parcel, &2i32)?; // ResolveInfo.serviceInfo
    package_item(parcel, Some(&service.className), &service.packageName, value.serviceLabelResourceId,
        value.serviceNonLocalizedLabel.clone(), value.componentIconResourceId, value.componentLogoResourceId,
        value.componentBannerResourceId, service.metadata.iter(), value.metadataPresent)?;
    write_application(parcel, value)?;
    string8(parcel, Some(&service.processName))?;
    string8(parcel, value.componentSplitName.as_deref())?;
    strings8(parcel, Some(&value.componentAttributionTags), |value| Some(value.as_str()))?;
    ints(parcel, &[value.componentDescriptionResourceId, i32::from(value.componentEnabled),
        i32::from(value.componentExported), i32::from(value.directBootAware)])?;
    string8(parcel, service.permission.as_deref())?;
    ints(parcel, &[service.flags, value.foregroundServiceType])?;
    // The accessibility query does not request GET_RESOLVED_FILTER.
    ints(parcel, &[0, matched.priority, 0, matched.matchValue, -1, matched.labelResourceId])?;
    label(parcel, matched.nonLocalizedLabel.as_ref().map(|label| label.encode_utf16().collect()))?;
    write(parcel, &matched.iconResourceId)?;
    string8(parcel, None)?;
    const FLAG_SYSTEM: i32 = 1;
    ints(parcel, &[USER_CURRENT, i32::from(value.applicationFlags & FLAG_SYSTEM != 0),
        0, 0, 0, 0, 0, USER_CURRENT])
}
