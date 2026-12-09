// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/**
 * @hide Exact private owner capabilities for the Native PermissionController process.
 *
 * This is not a general service cache.  Version 1 is valid only in the bindApplication for
 * {@code com.android.permissioncontroller}; every Binder is a real system_server owner endpoint.
 * ActivityThread revalidates the duplicated launch identity and each interface descriptor before
 * giving the handles to that package image's synchronous Application constructor.
 */
parcelable NativePermissionControllerBinders {
    /** 0 means absent; 1 selects the complete fixed-field carrier below. */
    int version;
    long processGeneration;
    long packageGeneration;
    String packageName;
    int uid;
    int userId;

    @nullable IBinder packageService;
    @nullable IBinder permissionService;
    @nullable IBinder permissionManager;
    @nullable IBinder appOpsService;
    @nullable IBinder roleService;
}
