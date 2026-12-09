// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;
import com.android.server.pm.nativepackage.NativeApplicationResources;
import com.android.server.pm.nativepackage.NativeServiceMetaData;

/** Package-issued ResolveInfo.activityInfo facts consumed by the original Widget owner.
 * The ApplicationInfo paths, metadata and label/icon facts all belong to the SAME Computer.
 * This does not open XML, instantiate a provider or transfer Widget authority to Package.
 * NativeServiceMetaData is the existing Package component Bundle-value transport, not
 * a Service owner, cache or a second metadata interpretation. */
parcelable NativeReceiverResolveInfo {
    String packageName;
    String className;
    int flags;
    boolean directBootAware;
    boolean metadataPresent;
    NativeServiceMetaData[] metadata;
    int applicationFlags;
    NativeApplicationResources applicationResources;
    int labelResourceId;
    @nullable String nonLocalizedLabel;
    int applicationLabelResourceId;
    @nullable String applicationNonLocalizedLabel;
    int iconResourceId;
    int applicationIconResourceId;
}
