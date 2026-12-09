// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

parcelable NativeBackupRestoreSet {
    @nullable String name;
    @nullable String device;
    long token;
    int transportFlags;
}
