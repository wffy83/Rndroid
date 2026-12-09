// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;
import com.android.server.pm.nativepackage.NativeServiceMetaData;
import com.android.server.pm.nativepackage.NativeApplicationResources;

/** @hide One live Package ProviderInfo projection for current APP consumers. */
parcelable NativeProviderComponent {
    String packageName;
    String className;
    boolean enabled;
    boolean forceUriPermissions;
    NativeServiceMetaData[] metadata;
    NativeApplicationResources applicationResources;
    /** Original ComponentResolver-registered authority string, not reconstructed aliases. */
    @nullable String authority;
}
