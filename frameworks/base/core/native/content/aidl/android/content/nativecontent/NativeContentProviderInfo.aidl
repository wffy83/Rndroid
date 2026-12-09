// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.NativeLibraryNamespaceInfo;
import android.content.nativecontent.NativeContentMetaDataEntry;
import android.content.nativecontent.NativeContentProviderPathPermission;
import android.content.nativecontent.NativeContentProviderPattern;
import android.content.nativecontent.NativeContentProviderProcessSeed;

/**
 * Native-only ProviderInfo/ApplicationInfo projection used for ActivityThread installation and
 * the subsequent publication match. Package/AMS remain authoritative for every field.
 */
parcelable NativeContentProviderInfo {
    long packageGeneration;
    /** ApplicationInfo paths, independent of Storage readiness or provider multiprocess mode. */
    boolean applicationSharedUid;
    String applicationBaseCodePath;
    String[] applicationSplitNames;
    String[] applicationSplitCodePaths;
    String applicationDataDir;
    @nullable String applicationCredentialProtectedDataDir;
    @nullable String applicationDeviceProtectedDataDir;
    boolean applicationDefaultToDeviceProtectedStorage;
    String packageName;
    String className;
    String processName;
    @nullable String splitName;
    String[] attributionTags;

    /** Exact manifest declaration and Java String.split(";", 0) result. */
    String declaredRawAuthority;
    String[] declaredAuthoritySegments;
    /** ComponentResolver's global first-wins registration for this original/clone variant. */
    @nullable String registeredAuthority;
    String[] registeredAuthoritySegments;

    int userId;
    int uid;

    boolean installed;
    boolean hidden;
    boolean stopped;
    boolean instantApp;
    boolean suspended;
    boolean virtualPreload;
    boolean componentManifestEnabled;
    boolean componentEffectiveEnabled;
    boolean applicationManifestEnabled;
    boolean applicationEffectiveEnabled;
    boolean exported;
    boolean directBootAware;
    boolean visibleToInstantApps;

    @nullable String readPermission;
    @nullable String writePermission;
    boolean grantUriPermissions;
    boolean forceUriPermissions;
    NativeContentProviderPattern[] uriPermissionPatterns;
    NativeContentProviderPathPermission[] pathPermissions;

    boolean multiprocess;
    int initOrder;
    int providerFlags;
    boolean singleUser;
    boolean syncable;
    boolean systemApp;
    boolean updatedSystemApp;
    boolean safeModeEligible;
    int targetSdkVersion;
    /** Raw API-34 ApplicationInfo flags after per-user bits are applied. */
    int applicationFlags;
    /** Raw API-34 ApplicationInfo privateFlags after per-user bits are applied. */
    int applicationPrivateFlags;

    NativeContentMetaDataEntry[] providerMetaData;
    NativeContentMetaDataEntry[] applicationMetaData;

    /**
     * Present for an ordinary same-process/shared-UID foreign bind member, or when canRunHere()
     * selected a foreign multiprocess provider. Package code and Storage/AppData facts are
     * joined by AMS before this existing carrier crosses into ActivityThread.
     */
    boolean loadedPackageContextPresent;
    String loadedPackageSelectedIsa;
    String loadedPackageNativeImagePath;
    byte[] loadedPackageNativeImageId;
    String loadedPackageBaseResourcePath;
    String[] loadedPackageSplitResourcePaths;
    String[] loadedPackageSharedLibraryResourcePaths;
    String[] loadedPackageOverlayPaths;
    boolean loadedPackageHasBaseConfigurationSplits;
    int[] loadedPackageBaseConfigurationSplitIndices;
    long loadedPackageStorageGeneration;
    String loadedPackageBaseCodePath;
    String[] loadedPackageSplitNames;
    String[] loadedPackageSplitCodePaths;
    boolean loadedPackageSharedUid;
    String loadedPackageDataDir;
    String loadedPackageCredentialProtectedDataDir;
    String loadedPackageDeviceProtectedDataDir;
    boolean loadedPackageDefaultToDeviceProtectedStorage;
    boolean loadedPackageAppDataAllowed;
    boolean loadedPackageAppDataPathsVerified;
    boolean loadedPackageCredentialEncryptedStorageUnlocked;
    boolean loadedPackageCredentialProtectedDataPrepared;
    boolean loadedPackageDeviceProtectedDataPrepared;

    NativeLibraryNamespaceInfo applicationNativeLibraries;
    NativeContentProviderProcessSeed process;
}
