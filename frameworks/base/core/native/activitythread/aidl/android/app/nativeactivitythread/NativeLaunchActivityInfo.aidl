// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeActivityWindowLayout;
import com.android.server.pm.nativepackage.NativeApplicationResources;

/** Same selected ActivityInfo/ApplicationInfo fields for the original launch transaction. */
parcelable NativeLaunchActivityInfo {
    String packageName;
    String className;
    @nullable String activitySplitName;
    String[] activityAttributionTags;
    String processName;
    int uid;
    int flags;
    /** Original ApplicationInfo received within this ActivityInfo, distinct from bindApplication. */
    long applicationInfoCreateTimestamp;
    char[] applicationPackageName;
    @nullable char[] applicationName;
    boolean applicationEnabled;
    int applicationFlags;
    int applicationPrivateFlags;
    long applicationLongVersionCode;
    int applicationCompileSdkVersion;
    @nullable String applicationCompileSdkCodename;
    int applicationRequiresSmallestWidthDp;
    @nullable String applicationPrimaryCpuAbi;
    @nullable String applicationSecondaryCpuAbi;
    boolean applicationCpuAbiOverride;
    @nullable String applicationCodePath;
    @nullable char[] activityLaunchToken;
    int activityLabelResourceId;
    @nullable String activityNonLocalizedLabel;
    int applicationLabelResourceId;
    @nullable String applicationNonLocalizedLabel;
    int applicationIconResourceId;
    int activityThemeResourceId;
    int applicationThemeResourceId;
    int targetSdkVersion;
    int activityLaunchMode;
    int activitySoftInputMode;
    int activityConfigChanges;
    int activityColorMode;
    int activityUiOptions;
    @nullable String activityRequiredDisplayCategory;
    int activityDocumentLaunchMode;
    int activityMaxRecents;
    int activityPersistableMode;
    int activityScreenOrientation;
    int activityResizeMode;
    int activityLockTaskLaunchMode;
    @nullable String activityRequestedVrComponent;
    @nullable String activityTaskAffinity;
    @nullable String activityTargetActivity;
    int activityRotationAnimation;
    int activityPrivateFlags;
    int activityIconResourceId;
    @nullable NativeActivityWindowLayout activityWindowLayout;
    float activityMaxAspectRatio;
    float activityMinAspectRatio;
    boolean activitySupportsSizeChanges;
    @nullable String activityParentActivityName;
    @nullable String permission;
    boolean exported;
    boolean directBootAware;
    long packageGeneration;
    NativeApplicationResources applicationResources;
}
