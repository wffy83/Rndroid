// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.rollback.nativerollback;

import com.android.server.rollback.nativerollback.NativePackageRollbackInfo;
import com.android.server.rollback.nativerollback.NativeVersionedPackage;

parcelable NativeRollbackInfo {
    int rollbackId;
    NativePackageRollbackInfo[] packages;
    boolean staged;
    NativeVersionedPackage[] causePackages;
    int committedSessionId = -1;
}
