// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeApplicationStorageData;
import android.app.nativeactivitythread.NativeApplicationService;
import android.app.nativeactivitythread.NativeContentProviderBindBatch;
import android.app.nativeactivitythread.NativePermissionControllerBinders;
import android.app.nativeactivitythread.NativeApplicationClassInfo;
import android.app.nativeactivitythread.NativeNetworkSecurityConfigInfo;
import android.app.nativeactivitythread.NativeConfigurationData;
import android.app.nativeactivitythread.NativeCompatibilityInfoData;
import android.app.nativeactivitythread.NativeContentCaptureOptionsData;
import android.app.nativeactivitythread.NativeLaunchBundle;

import android.content.nativecontent.NativeLibraryNamespaceInfo;

/** @hide Package/process facts installed before any Native component callback. */
parcelable NativeBindApplicationData {
    String processName;
    String packageName;
    int uid;
    int userId;
    int targetSdkVersion;
    long[] disabledCompatChanges;
    boolean persistent;
    boolean isolated;
    boolean sdkSandbox;
    NativeApplicationStorageData storageData;

    /**
     * 0 is legacy/absent and must fail closed; 1 selects the enclosed v1 providerBatch. Unknown
     * versions must fail closed. This field and providerBatch are appended so the existing
     * bindApplication transaction and all earlier fields retain their wire order.
    */
    int providerBatchPresenceVersion;
    NativeContentProviderBindBatch providerBatch;

    /**
     * Actual AMS bindApplication fact.  This is true only when this process was created for a
     * restricted full-backup/full-restore launch; a later backup request may not self-assert or
     * retroactively change it.
    */
    boolean restrictedBackupMode;

    /**
     * Primary LoadedApk immutable Package facts. boundPackageGeneration is the exact Package
     * generation already joined into storageData.packageGeneration; boundPackageUid is the
     * package's full per-user UID and can differ from uid only for isolated/SDK-sandbox launches.
     * Split arrays are parallel and retain the Package snapshot's split-name mapping.
     */
    long boundPackageGeneration;
    int boundPackageUid;
    boolean boundPackageSharedUid;
    String boundPackageBaseCodePath;
    String[] boundPackageSplitNames;
    String[] boundPackageSplitCodePaths;
    String boundPackageNativeRuntimePath;

    /**
     * Package/ABI launch projection for the independently loadable Native application image.
     * selectedIsa is the exact ISA retained by AMS's ProcessRecord. nativeImagePath is a
     * canonical read-only-system path distinct from boundPackageNativeRuntimePath. nativeImageId
     * is exactly 32 build-produced bytes. AMS transports all three unchanged and never derives an
     * image identity from either path.
     */
    String boundPackageSelectedIsa;
    String boundPackageNativeImagePath;
    byte[] boundPackageNativeImageId;

    /**
     * 0/1 are legacy/incomplete and must fail closed; 2 selects the appended API-34
     * ApplicationInfo flags projection. Both booleans are Package's exact FLAG_SYSTEM and
     * FLAG_DEBUGGABLE facts for boundPackageGeneration. ActivityThread transports them unchanged
     * and must not derive either from package names, code paths, UID, or the build variant.
     */
    int boundPackageApplicationFlagsPresenceVersion;
    boolean boundPackageIsSystemApp;
    boolean boundPackageIsDebuggable;

    /**
     * Appended owner-specific private capability for the Native PermissionController Application.
     * Version 0 is the mandatory empty value for every other package.  ActivityThread rejects an
     * incomplete, stale, misdirected, or unknown-version value before loading application code.
     */
    NativePermissionControllerBinders permissionControllerBinders;

    /**
     * Explicit ActivityThread crash-runtime attachment gate. Version 1 means AMS intentionally
     * selected the API-34 default Instrumentation and an inactive Profiler for this bind.
     * instrumentationMode/profilerMode value 0 encode exactly those states. Non-zero modes are
     * reserved for future generation-bound instrumentation-image and real profiler-control
     * carriers and must fail closed until their original owners are attached. Legacy version 0
     * must not silently publish component callbacks with an assumed crash path.
     */
    int crashRuntimePresenceVersion;
    int instrumentationMode;
    int profilerMode;
    NativeApplicationClassInfo applicationClasses;
    NativeNetworkSecurityConfigInfo networkSecurity;

    /** Same-generation Package ApplicationInfo resource assets used by LoadedApk.getAssets(). */
    int boundPackageResourcesPresenceVersion;
    String boundPackageBaseResourcePath;
    String[] boundPackageSplitResourcePaths;
    String[] boundPackageSharedLibraryResourcePaths;
    String[] boundPackageOverlayPaths;
    /** Distinguishes null ApplicationInfo.overlayPaths from an allocated empty array. */
    boolean boundPackageOverlayPathsPresent;
    /** Original generated bind-time ApplicationInfo.createTimestamp uptime. */
    long boundPackageApplicationInfoCreateTimestamp;
    boolean boundPackageHasBaseConfigurationSplits;
    int[] boundPackageBaseConfigurationSplitIndices;
    /** AMS copies the retained WPC configuration and its selected application compatibility. */
    NativeConfigurationData configuration;
    NativeCompatibilityInfoData compatibilityInfo;
    /** Same generated ApplicationInfo.flags used for density compatibility at bind. */
    int applicationInfoFlags;
    /** Named ApplicationInfo projection; not a partial privateFlagsExt mask. */
    boolean applicationOnBackInvokedCallbackEnabled;
    /** Original nullable ContentCaptureOptions, including an explicit null at the AMS UID gate. */
    @nullable NativeContentCaptureOptionsData contentCaptureOptions;
    /** Original nullable SharedMemory descriptor selected by AMS's FontManagerInternal lookup. */
    @nullable ParcelFileDescriptor serializedSystemFontMap;
    /** Original nullable Bundle sent before H.BIND_APPLICATION, not a key DTO. */
    @nullable NativeLaunchBundle coreSettings;
    /** Same Package snapshot's ApplicationInfo.isProfileable(), independent of shell profiling. */
    boolean applicationProfileable;
    NativeLibraryNamespaceInfo boundPackageNativeLibraries;
    /** Original ActivityManagerService common-services map for this process kind. */
    NativeApplicationService[] commonServices;
}
