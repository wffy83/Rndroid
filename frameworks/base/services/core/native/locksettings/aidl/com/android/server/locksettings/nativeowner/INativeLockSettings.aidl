// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.locksettings.nativeowner;
import android.app.trust.IStrongAuthTracker;
import com.android.internal.widget.ICheckCredentialProgressCallback;
import com.android.server.locksettings.nativeowner.LockscreenCredential;
import com.android.server.locksettings.nativeowner.NativeCredentialCheckResult;

/** Owner-specific LockSettings calls used by Framework. */
@SensitiveData
interface INativeLockSettings {
    @nullable char[] getString(in @nullable char[] key, in @nullable char[] defaultValue, int userId);
    boolean getBoolean(in @nullable char[] key, boolean defaultValue, int userId);
    void registerStrongAuthTracker(in IStrongAuthTracker tracker);
    /** Original permission-checked, separate-challenge-monitor protected storage read. */
    boolean getSeparateProfileChallengeEnabled(int userId);
    /** Original permission-checked credential type, on the same LockSettings authority. */
    int getCredentialType(int userId);
    NativeCredentialCheckResult checkCredential(in @nullable LockscreenCredential credential,
            int userId, in @nullable ICheckCredentialProgressCallback progressCallback);
    int getStrongAuthForUser(int userId);
    void userPresent(int userId);
    void unregisterStrongAuthTracker(in IStrongAuthTracker tracker);
}
