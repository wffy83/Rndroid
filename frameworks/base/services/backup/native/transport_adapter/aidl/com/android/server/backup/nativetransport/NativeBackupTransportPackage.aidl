// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

import com.android.server.backup.nativetransport.NativeBackupTransportCertificate;

parcelable NativeBackupTransportPackage {
    String packageName;
    long versionCode;
    int uid;
    NativeBackupTransportCertificate[] signerCertificates;
}
