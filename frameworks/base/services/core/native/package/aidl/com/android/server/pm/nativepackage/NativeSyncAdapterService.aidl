// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;
import com.android.server.pm.nativepackage.NativeServiceComponent;
import com.android.server.pm.nativepackage.NativeApplicationResources;

/** ResolveInfo/ServiceInfo facts for RegisteredServicesCache's SyncAdapter query.
 * XML parsing and persistent service selection remain with the Framework cache owner. */
parcelable NativeSyncAdapterService {
    NativeServiceComponent service;
    boolean directBootAware;
    int applicationVersionCode;
    NativeApplicationResources applicationResources;
}
