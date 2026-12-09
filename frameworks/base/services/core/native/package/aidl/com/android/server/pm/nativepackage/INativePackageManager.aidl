// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.NativePackageIdentity;
import com.android.server.pm.nativepackage.NativePackageDeclaredPermissions;
import com.android.server.pm.nativepackage.NativeDefaultPermissionPackage;
import com.android.server.pm.nativepackage.NativeBinderCallsStatsPackage;
import com.android.server.pm.nativepackage.NativeServiceComponent;
import com.android.server.pm.nativepackage.NativeSyncAdapterService;
import com.android.server.pm.nativepackage.NativeServiceApplicationInfo;
import com.android.server.pm.nativepackage.NativeAppOpsActivityRecognizerService;
import com.android.server.pm.nativepackage.NativeStatsdPackageInfo;
import com.android.server.pm.nativepackage.NativePackageInfo;
import com.android.server.pm.nativepackage.NativeApplicationInfo;
import com.android.server.pm.nativepackage.NativeProviderComponent;
import com.android.server.pm.nativepackage.NativeKeyboardLayoutReceiver;
import com.android.server.pm.nativepackage.NativeUsageInstalledPackageInfo;
import com.android.server.pm.nativepackage.NativeInstalledPackageInfo;
import com.android.server.pm.nativepackage.NativeAppStandbyInstalledPackage;
import com.android.server.pm.nativepackage.NativeAppStandbyInstalledApplication;
import com.android.server.pm.nativepackage.NativeNetworkStackServiceCandidate;
import com.android.server.pm.nativepackage.NativeResourceActivity;
import com.android.server.pm.nativepackage.NativeSmsApplicationComponent;
import com.android.server.pm.nativepackage.NativeServiceResolveInfo;
import com.android.server.pm.nativepackage.NativeReceiverResolveInfo;
import com.android.server.pm.nativepackage.NativeSearchActivity;
import com.android.server.pm.nativepackage.NativeShortcutActivity;
import com.android.server.pm.nativepackage.NativeActivityInfo;
import com.android.server.pm.nativepackage.NativeActivityOptionsSlice;
import com.android.server.pm.nativepackage.NativeActivityOptionIntent;
import com.android.server.pm.nativepackage.NativeHomeActivities;

/**
 * @hide Package owner's first Native Framework surface, published as `package`.
 *
 * This is deliberately not a method-for-method copy of the Java IPackageManager facade.  The
 * first Native process/component phase consumes Package identity as one coherent snapshot.  The
 * Binder implementation derives the caller and caller user from the transaction; neither is a
 * client-supplied authority argument.
 *
 * Keep every method ID explicit: offsets 59, 60 and 61 are reserved for the original manual
 * Property/protected-broadcast transactions in package_manager/src/uid_abi.rs. Those methods
 * retain their original Parcelable/UTF-16 wire bodies on this same published Binder. The three
 * generated methods that previously collided use 69, 70 and 71; all other IDs stay unchanged.
 */
interface INativePackageManager {
    /** ApplicationPackageManager's live authority lookup, with Binder caller visibility. */
    @nullable NativeProviderComponent resolveAppContentProvider(@nullable String authority, long flags, int userId) = 0;
    /** ApplicationPackageManager's live component lookup, including GET_META_DATA. */
    @nullable NativeProviderComponent getAppProviderInfo(String packageName, String className,
            long flags, int userId) = 1;
    /** Original explicit user component setting; no effective-enabled substitution. */
    int getAppComponentEnabledSetting(String packageName, String className, int userId) = 2;
    /** Public IPackageManager.getPackageUid with flags=0, as used by current Framework callers. */
    int getPackageUidForUser(@nullable String packageName, int userId) = 3;
    /** Internal system/root AppGlobals query used by AMS PACKAGE_CHANGED component cleanup.
     * Returns explicit per-user state, not manifest/effective enabled state. Unknown users are
     * disabled; a missing package is an error, but an undefined class in a known package is not.
     * This does not expose the arbitrary-app getComponentEnabledSetting API. */
    int getSystemComponentEnabledSetting(String packageName, String className, int userId) = 4;
    /** Current ApplicationInfo flags consumed by Framework: explicit direct-boot classes or
     * LoadedApk's GET_SHARED_LIBRARY_FILES | MATCH_DIRECT_BOOT_AUTO. Other flags remain explicit
     * unfinished operations, not ignored bits. */
    @nullable NativeApplicationInfo getApplicationInfo(String packageName, long flags, int userId) = 5;
    /** Original hasSigningCertificate with CERT_INPUT_SHA256; no name normalization or cache. */
    boolean hasSha256SigningCertificate(String packageName, in byte[] certificate) = 6;
    /** Original installed/filtered controller identity in the actual Binder caller's user. */
    String getPermissionControllerPackageName() = 7;
    /** Returns the package in the Binder caller's user, or null when absent or not visible. */
    @nullable NativePackageIdentity getPackageIdentity(String packageName) = 8;

    /**
     * Returns visible packages owning `uid` in original Settings member order.
     *
     * Ordinary callers may query only their own Android user. Root and system may inspect another
     * user for their existing process/component lifecycle duties.
     */
    NativePackageIdentity[] getPackagesForUid(int uid) = 9;

    /** GET_PERMISSIONS projection for the Context user, with original caller/user enforcement. */
    @nullable NativePackageDeclaredPermissions getDeclaredPermissions(String packageName, int userId) = 10;

    /** Original Package facade delegates to the same PermissionManagerInternal authority. */
    int checkPermission(@nullable String permissionName, @nullable String packageName, int userId) = 11;

    /** Computer's original UID permission delegation, including the shared shell delegate. */
    int checkUidPermission(String permissionName, int uid) = 12;

    /** Default policy's original installed-package query flags and explicit USER_SYSTEM. */
    NativeDefaultPermissionPackage[] getDefaultPermissionPackages() = 13;

    /** Same default-policy PackageInfo flags and USER_SYSTEM, with normal name resolution. */
    @nullable NativeDefaultPermissionPackage getDefaultPermissionPackage(String packageName) = 14;

    /** Package's available-feature table; instant callers are permitted, with no user filter. */
    boolean hasSystemFeature(@nullable String name, int version) = 15;

    /**
     * Internal system/root DefaultPermissionGrantPolicy service-list input. Not the public
     * queryIntentServices API: only the policy's action and optional DEFAULT category occur.
     * Returns every matching component's package in resolver order, including duplicates.
     */
    String[] getDefaultPermissionServicePackages(String action, boolean defaultCategory, int userId) = 16;

    /** Internal policy input, returned as flattened ComponentName, not a grant decision. */
    @nullable String resolveDefaultPermissionActivity(String action, in String[] categories,
            @nullable String dataUri, @nullable String mimeType, @nullable String packageName,
            int userId) = 17;

    /** Internal policy's original uncached content-provider metadata lookup. */
    @nullable String getDefaultPermissionProviderPackage(String authority, int userId) = 18;
    /** Internal system/root service-management query: original GET_SERVICES|GET_META_DATA.
     * No arbitrary APP query surface or caller-supplied identity is exposed here. */
    NativeServiceComponent[] querySystemServiceComponents(String action,
            in @nullable char[] packageName, int userId) = 19;
    /** Same service query with ManagedServices' explicit PackageManager extra flags.
     * The default method above retains the live user-state direct-boot selection. */
    NativeServiceComponent[] querySystemServiceComponentsWithExtraFlags(String action,
            in @nullable char[] packageName, int userId, int extraFlags) = 20;
    /** Original management getServiceInfo: GET_META_DATA and both direct-boot classes. */
    @nullable NativeServiceComponent getSystemServiceComponent(in char[] packageName,
            in char[] className, int userId) = 21;
    /** Internal system/root getApplicationInfo(flags=0), using the Context user. */
    @nullable NativeServiceApplicationInfo getSystemServiceApplicationInfo(in char[] packageName,
            int userId) = 22;
    /** System Context PackageManager.resolveServiceAsUser for AppOpsPolicy's fixed action,
     * GET_SERVICES|GET_META_DATA|MATCH_DISABLED_UNTIL_USED_COMPONENTS and both direct-boot bits.
     * Returns only the first resolver result; no Role/AppOps decision is made by Package. */
    @nullable NativeAppOpsActivityRecognizerService resolveAppOpsActivityRecognizerService(
            String packageName) = 23;

    /** Fixed PackageInfo flags used by StatsCompanion's complete UID-map snapshot. */
    NativeStatsdPackageInfo[] getStatsdUidMapPackages(in int[] userIds) = 24;
    /** Fixed GET_SIGNING_CERTIFICATES|MATCH_ANY_USER package-update projection. */
    @nullable NativeStatsdPackageInfo getStatsdPackageInfo(String packageName, int uid) = 25;

    /**
     * BinderCallsStats' one-time system-user UPDATE_DEVICE_STATS trustlist input.
     *
     * The owner applies MATCH_DIRECT_BOOT_AWARE|MATCH_DIRECT_BOOT_UNAWARE and the original
     * PermissionManager grant check. This is not an arbitrary permission, flag, or user query.
     */
    NativeBinderCallsStatsPackage[] getBinderCallsStatsTrustedPackages() = 26;

    /** Uncached PackageInfo for flags=0 or GET_META_DATA, with original visibility and
     * cross-user checks. Other flag paths are not silently approximated. */
    @nullable NativePackageInfo getPackageInfo(@nullable String packageName, long flags, int userId) = 27;

    /** Context-user single-component operation. Caller identity is always the Binder identity.
     * State-changing effects are not yet complete; such requests fail before mutation. */
    void setComponentEnabledSetting(String packageName, String className, int newState,
            int flags, int userId) = 28;

    /** Uncached configured component package, validated against the system-user factory image. */
    @nullable String getAttentionServicePackageName() = 29;
    @nullable String getSystemCaptionsServicePackageName() = 30;
    /** AppBindingUtils' system/root queryIntentServices(intent, null, flags=0, userId).
     * All candidates are returned; the calling AppBinding owner validates multiplicity/permission. */
    NativeServiceComponent[] queryAppBindingServiceComponents(String action,
            in char[] packageName, int userId) = 31;
    /** Original name-only UID query; do not require NativePackageIdentity metadata. */
    @nullable String[] getPackageNamesForUid(int uid) = 32;
    /** Original uncached IPackageManager getter; no visibility/permission query is added. */
    @nullable String getSdkSandboxPackageName() = 33;
    /** Input KeyboardLayoutManager's original system-user queryBroadcastReceiversAsUser
     * with GET_META_DATA and both explicit direct-boot matching bits. Package only resolves
     * ActivityInfo/ResolveInfo facts; the Context PackageManager loads labels and XML later. */
    NativeKeyboardLayoutReceiver[] querySystemKeyboardLayoutReceivers() = 34;
    /** PMS.mServicesExtensionPackageName, fixed at the successful boot scan. */
    @nullable String getServicesSystemSharedLibraryPackageName() = 35;
    /** UsageStatsService's original MATCH_UNINSTALLED_PACKAGES query at unlock time.
     * Rows retain ComputerEngine Settings order, PackageInfo name projection and install time.
     * Only system/root may call this internal projection. Appended to preserve existing Binder
     * transaction IDs across incremental image updates. */
    NativeUsageInstalledPackageInfo[] getUsageInstalledPackagesAsUser(int userId) = 36;
    /** Original getInstalledPackages with GET_PERMISSIONS, MATCH_KNOWN_PACKAGES and both
     * direct-boot flags. Other generation branches are not silently approximated. */
    NativeInstalledPackageInfo[] getInstalledPackagePermissionsAsUser(long flags, int userId) = 37;
    NativeInstalledPackageInfo[] getPackagesHoldingPermissions(in String[] permissions, long flags, int userId) = 38;
    /** Original getServiceInfo's complete same-query ServiceInfo/ApplicationInfo facts.
     * The existing projection's ResolveInfo-only label is absent for this direct query.
     * Null is ApplicationPackageManager's NameNotFound path; no second ApplicationInfo
     * query or cached IMMS result is used. Original transaction position is unchanged. */
    @nullable NativeServiceResolveInfo getServiceInfo(String packageName, String className,
            long flags, int userId) = 39;
    /** AppStandby defaults: getInstalledPackagesAsUser(MATCH_DISABLED_COMPONENTS, 0). */
    NativeAppStandbyInstalledPackage[] getAppStandbyInstalledPackagesForSystemUser() = 40;
    /** AppStandby phase 500: getInstalledApplications(SYSTEM_PACKAGE_FLAGS), same Context PM. */
    NativeAppStandbyInstalledApplication[] getAppStandbyInstalledSystemApplications() = 41;
    /** ExplicitHealthCheckServiceImpl's fixed INetworkStackConnector query, flags=0.
     * Caller identity remains the actual APP Binder UID, not a system-management query. */
    NativeNetworkStackServiceCandidate[] queryNetworkStackServices(int contextUserId) = 42;
    /** RegisteredServicesCache's fixed SyncAdapter action, GET_META_DATA and both explicit
     * direct-boot classes. The cache's bind-instant setting only adds MATCH_INSTANT. */
    NativeSyncAdapterService[] querySyncAdapterServices(int userId, boolean allowInstant) = 43;
    /** Original connectivity resource Intent/MATCH_SYSTEM_ONLY Activity query, in resolver order. */
    NativeResourceActivity[] querySystemResourceActivities(String action, int userId) = 44;
    /** Original system setup Activity query in resolver order, on the actual Context user.
     * Nonempty metadata/upgrade UI remains a separate explicit consumer boundary. */
    String[] queryUpgradeSetupActivities(long flags, int userId) = 45;
    /** Original single-name getPackageInfoAsUser(GET_PERMISSIONS), nullable only on NameNotFound. */
    @nullable NativeInstalledPackageInfo getPackagePermissionsAsUser(String packageName, int userId) = 46;
    /** Original Computer.getNameForUid, including sharedUserName:appId. */
    @nullable String getNameForUid(int uid) = 47;
    /** Deprecated IPackageManagerBase.hasSystemUidErrors: original binder method returns false. */
    boolean hasSystemUidErrors() = 48;
    /** Explicit Context PackageManager.resolveActivity with flags=0. Caller/user visibility,
     * direct-Boot filtering and the same Computer component resolver remain Package-owned. */
    @nullable String resolveExplicitActivity(String packageName, String className,
            long flags, int userId) = 49;
    /** Original Context resolveActivity filter facts. Package captures calling identity and
     * chooses preferred/ResolverActivity on one Computer; null is only genuine no match. */
    @nullable String resolveActivity(@nullable String action, in String[] categories,
            @nullable String dataUri, @nullable String resolvedType,
            @nullable String packageName, @nullable String componentPackage,
            @nullable String componentClass, int intentFlags, long flags, int userId) = 50;
    /** Original getPropertyAsUser(application) boolean projection: -1 is absent or filtered,
     * 0 is a present false/non-boolean property, and 1 is a present true property. */
    int getApplicationBooleanProperty(String propertyName, String packageName, int userId) = 51;
    /** Returns the same PackageInstaller Binder retained by the Package owner. */
    @nullable IBinder getPackageInstaller() = 52;
    /** SmsApplication.getApplicationCollectionInternal's seven ordered Context PackageManager
     * component queries. Only its exact action/kind/MIME/smsto combinations and explicit
     * MATCH_DIRECT_BOOT_AWARE|UNAWARE flags are admitted; caller identity is Binder-derived. */
    NativeSmsApplicationComponent[] querySmsApplicationComponents(String action, int kind,
            @nullable String dataUri, @nullable String mimeType, long flags, int userId) = 53;
    /** ComputerEngine.getHarmfulAppWarning, including its Binder caller's cross-user and
     * SET_HARMFUL_APP_WARNINGS checks; null is the persisted absent-warning value. */
    @nullable String getHarmfulAppWarning(String packageName, int userId) = 54;
    /** Original ComputerEngine query, preserving caller/user filtering and persisted state. */
    boolean isPackageSuspendedForUser(String packageName, int userId) = 55;
    /** PMS's original stopped-state operation with the actual Binder caller identity. */
    void setPackageStoppedState(String packageName, boolean stopped, int userId) = 56;
    /** ApplicationPackageManager's original uncached service query. The reached IMMS
     * implicit Intent and disabled/direct-boot flags use the same Computer and resolver;
     * unpaired explicit/instant/other-generation branches are not empty results. */
    NativeServiceResolveInfo[] queryIntentServices(@nullable String action,
            in String[] categories, @nullable String dataUri, @nullable String resolvedType,
            @nullable String packageName, @nullable String componentPackage,
            @nullable String componentClass, int intentFlags, long flags, int userId) = 57;
    /** Original uncached application setting; includes Computer user/caller visibility. */
    int getApplicationEnabledSetting(String packageName, int userId) = 58;
    /** Original application transition. Unpaired transition effects fail before mutation. */
    void setApplicationEnabledSetting(String packageName, int newState, int flags, int userId,
            @nullable String callingPackage) = 69;
    /** Original AppWidgetServiceImpl's uncached APPWIDGET_UPDATE receiver query. The
     * service, not Package, clears/restores the original incoming identity and supplies
     * its live profile-derived direct-boot flags. Results retain the same Computer's
     * ActivityInfo/ApplicationInfo/metadata; no pre-filtered provider-name array. */
    NativeReceiverResolveInfo[] queryWidgetReceivers(@nullable String packageName, @nullable String componentPackage,
            @nullable String componentClass, long flags, int userId) = 70;
    /** Original getReceiverInfo, shared by Widget's flags=0 and Input's metadata
     * query. Keep each call's flags, user and fresh Computer snapshot. */
    @nullable NativeReceiverResolveInfo getReceiverInfo(String packageName,
            String className, long flags, int userId) = 71;
    /** Widget SecurityPolicy's live IPackageManager.isInstantApp query. */
    boolean isInstantPackage(String packageName, int userId) = 62;
    /** Computer's original name projection, used by Widget's Remote-only legacy
     * receiver fallback. No client cache, rename authority or class registry. */
    String[] getCanonicalPackageNames(in String[] packageNames) = 63;
    /** Original ordered metadata-only ProviderInfo query; Binder derives calling user. */
    NativeProviderComponent[] queryAppContentProviders(@nullable String processName,
            int uid, long flags, @nullable String metaDataKey) = 64;
    /** IPackageManagerBase: clear identity, query the same Context RoleManager, firstOrNull. */
    @nullable String getWellbeingPackageName() = 65;
    /** Original HEADLESS_APP_CHECK_FLAGS installed-system-package query, active ArrayMap order. */
    String[] getAppStandbyHeadlessCandidates() = 66;
    /** Original MAIN/LAUNCHER query with the same flags, in resolver order. */
    String[] queryAppStandbySystemLauncherPackages() = 67;
    /** Original MATCH_UNINSTALLED_PACKAGES getPackageUid used by AppStandby BatteryStats. */
    int getAppStandbyBatteryStatsUid(@nullable String packageName, int userId) = 68;
    /** Ordered activityInfo.packageName projection of the original implicit,
     * no-data queryIntentReceivers path. Package keeps caller/user/flags and
     * Computer resolution; this does not scan APKs or load resources. */
    String[] queryReceiverPackageNames(@nullable String action, int intentFlags,
            long flags, int userId) = 72;
    /** Original PMS mSafeMode field, with no caller-specific query or permission filter. */
    boolean isSafeMode() = 73;
    /** Same Computer getInstalledPackages result, projected while generating each PackageInfo. */
    NativePackageInfo[] getInstalledPackageInfos(long flags, int userId) = 74;
    /** Original UTF-16 nullable package name, with the same Computer access/filter prefix. */
    @nullable NativePackageInfo getPackageInfoOriginal(in @nullable char[] packageName,
            long flags, int userId) = 75;
    /** Same captured IPackageManager.getPackageUid, preserving its original flags. */
    int getPackageUidWithFlags(@nullable String packageName, long flags, int userId) = 76;
    /** Original ShortcutService query via its retained Context PackageManager Binder. */
    NativeShortcutActivity[] queryShortcutActivities(String packageName, @nullable String className,
            boolean main, long flags, int userId) = 77;
    /** Separate original GET_META_DATA ActivityInfo query, with its own Computer. */
    @nullable NativeShortcutActivity getShortcutActivityMetadata(String packageName, String className,
            int userId) = 78;
    /** Searchables' original no-data queryIntentActivities through its retained mPm. */
    NativeSearchActivity[] querySearchActivities(String action, @nullable String packageName,
            @nullable String componentPackage, @nullable String componentClass,
            long flags, int userId) = 79;
    /** Same single resolve query, preserving its selected ActivityInfo fields. */
    @nullable NativeActivityInfo resolveActivityInfo(@nullable String action, in String[] categories,
            @nullable String dataUri, @nullable String resolvedType, @nullable String packageName,
            @nullable String componentPackage, @nullable String componentClass, int intentFlags,
            long flags, int userId) = 80;
    /** Original ApplicationPackageManager getActivityInfo, same Computer/caller. */
    @nullable NativeActivityInfo getActivityInfo(String packageName, String className,
            long flags, int userId) = 81;
    /** Original out-candidates and nullable default home; caller user is server-derived. */
    NativeHomeActivities getHomeActivities() = 82;
    /** Original PMS snapshot/cross-user/including-uninstalled query; returns exact nullable UTF-16. */
    @nullable char[] getSplashScreenTheme(String packageName, int userId) = 83;
    /** Original IPackageManagerBase snapshot/getCallingUserId -> Computer installer query. */
    @nullable String getInstallerPackageName(String packageName) = 84;
    /** Original PackageManager activity-options query used to populate Menu entries. */
    NativeActivityOptionsSlice queryIntentActivityOptions(@nullable String callerPackage,
            @nullable String callerClass, in @nullable NativeActivityOptionIntent[] specifics,
            in NativeActivityOptionIntent query, long flags, int userId) = 85;
    /** Original system component presentation override, scoped to an Android user. */
    void overrideLabelAndIcon(@nullable String packageName, @nullable String className,
            in @nullable char[] nonLocalizedLabel, int icon, int userId) = 86;
    void restoreLabelAndIcon(@nullable String packageName, @nullable String className, int userId) = 87;
}
