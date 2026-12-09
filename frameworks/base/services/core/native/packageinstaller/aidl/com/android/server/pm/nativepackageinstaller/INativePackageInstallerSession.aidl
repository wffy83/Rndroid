// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackageinstaller;

import android.os.ParcelFileDescriptor;
import com.android.server.pm.nativepackageinstaller.INativePackageInstallerStatusCallback;
import com.android.server.pm.nativepackageinstaller.INativeChecksumsReadyCallback;
import com.android.server.pm.nativepackageinstaller.NativeChecksum;
import com.android.server.pm.nativepackageinstaller.NativeDataLoaderParams;
import com.android.server.pm.nativepackageinstaller.NativeInstallationFile;
import com.android.server.pm.nativepackageinstaller.NativePreapprovalDetails;
import com.android.server.pm.nativepackageinstaller.NativeTrustedInstaller;

interface INativePackageInstallerSession {
    // Owner-specific synchronous requestChecksums start failures. Asynchronous calculation and
    // callback delivery failures are deliberately not folded into these codes.
    const int CHECKSUM_START_ERROR_FILE_NOT_FOUND = 1;
    const int CHECKSUM_START_ERROR_OWNER_UNAVAILABLE = 2;

    void setClientProgress(float progress);
    void addClientProgress(float progress);
    String[] getNames();
    ParcelFileDescriptor openWrite(String name, long offsetBytes, long lengthBytes);
    void stageFile(String name, long offsetBytes, long lengthBytes,
            in ParcelFileDescriptor source);
    // RollbackManager's system-only, whole-file staging operation.  Storage owns link/chmod/
    // restorecon and cleanup; PackageInstaller only authorizes the session transition.
    void stageViaHardLink(String target);
    @nullable ParcelFileDescriptor openRead(String name);
    void removeSplit(String splitName);
    void setChecksums(String name, in NativeChecksum[] checksums, in byte[] signature);
    // A null array is API-34 TRUST_ALL; a present empty array is TRUST_NONE. A present
    // non-empty array contains the exact trusted-installer certificate DER values.
    void requestChecksums(String name, int optional, int required,
            in @nullable NativeTrustedInstaller[] trustedInstallers,
            INativeChecksumsReadyCallback callback);
    void close();
    void commit(INativePackageInstallerStatusCallback callback, boolean forTransferred);
    void transfer(String packageName);
    void abandon();
    void seal();
    String[] fetchPackageNames();
    @nullable NativeDataLoaderParams getDataLoaderParams();
    void addInstallationFile(in NativeInstallationFile file);
    void removeInstallationFile(int location, String name);
    boolean isMultiPackage();
    int[] getChildSessionIds();
    void addChildSessionId(int childSessionId);
    void removeChildSessionId(int childSessionId);
    int getParentSessionId();
    boolean isStaged();
    int getInstallFlags();
    void requestUserPreapproval(in NativePreapprovalDetails details,
            INativePackageInstallerStatusCallback callback);
    boolean isApplicationEnabledSettingPersistent();
    boolean isRequestUpdateOwnership();
    @nullable ParcelFileDescriptor getAppMetadata();
    void setAppMetadata(in ParcelFileDescriptor source, long lengthBytes);
    void removeAppMetadata();
}
