// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackageinstaller;

import com.android.server.pm.nativepackageinstaller.NativeApkChecksum;

oneway interface INativeChecksumsReadyCallback {
    void onChecksumsReady(in NativeApkChecksum[] checksums);
}
