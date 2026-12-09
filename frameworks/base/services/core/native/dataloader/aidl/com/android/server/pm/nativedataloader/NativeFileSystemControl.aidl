// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.pm;

import android.content.pm.IPackageInstallerSessionFileSystemConnector;
import android.os.incremental.IIncrementalServiceConnector;
import android.os.incremental.IncrementalFileSystemControlParcel;

parcelable FileSystemControlParcel {
    @nullable IncrementalFileSystemControlParcel incremental;
    @nullable IIncrementalServiceConnector service;
    @nullable IPackageInstallerSessionFileSystemConnector callback;
}
