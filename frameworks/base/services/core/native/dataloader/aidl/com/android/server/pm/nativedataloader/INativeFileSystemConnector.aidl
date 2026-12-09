// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.pm;

import android.os.ParcelFileDescriptor;

// PackageInstaller-owned write edge consumed by a streaming DataLoaderService.
interface IPackageInstallerSessionFileSystemConnector {
    void writeData(String name, long offsetBytes, long lengthBytes,
            in ParcelFileDescriptor fd);
}
