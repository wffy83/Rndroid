// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

parcelable NativeBackupTransportUiTarget {
    String packageName;
    String className;
    @nullable String action;
    @nullable String dataUri;
    String[] categories;
    int flags;
}
