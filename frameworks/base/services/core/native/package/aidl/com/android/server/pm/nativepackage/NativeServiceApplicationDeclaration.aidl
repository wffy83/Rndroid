// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;
import com.android.server.pm.nativepackage.NativeApplicationProcessClass;
import com.android.server.pm.nativepackage.NativeApplicationSplitDependency;
import com.android.server.pm.nativepackage.NativeServiceMetaData;

/** @hide ApplicationInfo manifest values from the same snapshot as the selected service. */
parcelable NativeServiceApplicationDeclaration {
    int labelResourceId;
    @nullable String nonLocalizedLabel;
    int icon;
    int iconResourceId;
    int roundIconResourceId;
    int logoResourceId;
    int bannerResourceId;
    int descriptionResourceId;
    @nullable String className;
    String processName;
    @nullable String taskAffinity;
    @nullable String permission;
    int theme;
    int minSdkVersion;
    long longVersionCode;
    int installLocation;
    @nullable String manageSpaceActivityName;
    @nullable String backupAgentName;
    int uiOptions;
    int fullBackupContent;
    int dataExtractionRulesResourceId;
    boolean crossProfile;
    int networkSecurityConfigResourceId;
    int targetSandboxVersion;
    @nullable String classLoaderName;
    String[] splitNames;
    @nullable String[] splitClassLoaderNames;
    int compileSdkVersion;
    @nullable String compileSdkVersionCodename;
    @nullable String appComponentFactory;
    @nullable String zygotePreloadName;
    int gwpAsanMode;
    int memtagMode;
    int nativeHeapZeroInitialized;
    /** -1 for absent, 0 for false, 1 for true. */
    int requestRawExternalStorageAccess;
    int localeConfigResourceId;
    @nullable NativeServiceMetaData[] metadata;
    NativeApplicationProcessClass[] applicationClassesByProcess;
    NativeApplicationSplitDependency[] splitDependencies;
    String[] knownActivityEmbeddingCerts;
}
