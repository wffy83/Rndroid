// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

parcelable NativeBackupRestoreDescription {
    const int TYPE_NO_MORE_PACKAGES = 0;
    const int TYPE_KEY_VALUE = 1;
    const int TYPE_FULL_STREAM = 2;

    int dataType;
    @nullable String packageName;
}
