// Copyright 2020 The Android Open Source Project
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
// Modified for the Native Android port.

package rust

import (
	"testing"

	"android/soong/android"
)

func TestClippy(t *testing.T) {

	bp := `
		// foo uses the default value of clippy_lints
		rust_library {
			name: "libfoo",
			srcs: ["foo.rs"],
			crate_name: "foo",
		}
		// bar forces the use of the "android" lint set
		rust_library {
			name: "libbar",
			srcs: ["foo.rs"],
			crate_name: "bar",
			clippy_lints: "android",
		}
		// foobar explicitly disable clippy
		rust_library {
			name: "libfoobar",
			srcs: ["foo.rs"],
			crate_name: "foobar",
			clippy_lints: "none",
		}`

	var clippyLintTests = []struct {
		modulePath string
		fooFlags   string
	}{
		{"", "${config.ClippyDefaultLints}"},
		{"external/", ""},
		{"hardware/", "${config.ClippyVendorLints}"},
	}

	for _, tc := range clippyLintTests {
		t.Run("path="+tc.modulePath, func(t *testing.T) {

			result := android.GroupFixturePreparers(
				prepareForRustTest,
				// Test with the blueprint file in different directories.
				android.FixtureAddTextFile(tc.modulePath+"Android.bp", bp),
			).RunTest(t)

			r := result.ModuleForTests("libfoo", "android_arm64_armv8-a_dylib").MaybeRule("clippy")
			android.AssertStringEquals(t, "libfoo flags", tc.fooFlags, r.Args["clippyFlags"])

			r = result.ModuleForTests("libbar", "android_arm64_armv8-a_dylib").MaybeRule("clippy")
			android.AssertStringEquals(t, "libbar flags", "${config.ClippyDefaultLints}", r.Args["clippyFlags"])

			r = result.ModuleForTests("libfoobar", "android_arm64_armv8-a_dylib").MaybeRule("clippy")
			if r.Rule != nil {
				t.Errorf("libfoobar is setup to use clippy when explicitly disabled: clippyFlags=%q", r.Args["clippyFlags"])
			}
		})
	}
}

func TestNativeAndroidSeparateClippy(t *testing.T) {
	for _, tc := range []struct {
		name, module, fast, lints        string
		native, deviceClippy, deviceGate bool
	}{
		{"boot", "libnative_fixture", "debug", "", true, true, false},
		{"formal", "libnative_fixture", "release", "", true, true, true},
		{"reference", "libnative_fixture", "", "", false, true, true},
		{"mature", "libbinder_fixture", "debug", "", true, true, true},
		{"explicit-none", "libnative_fixture", "debug", "none", true, false, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			lints := tc.lints
			if lints == "" {
				lints = "default"
			}
			result := android.GroupFixturePreparers(
				prepareForRustTest,
				android.FixtureMergeEnv(map[string]string{
					"NATIVE_ANDROID_BUILD_MODE": tc.fast,
				}),
				android.FixtureModifyProductVariables(func(variables android.FixtureProductVariables) {
					variables.VendorVars = map[string]map[string]string{
						"native_android": {"enabled": map[bool]string{false: "false", true: "true"}[tc.native]},
					}
				}),
				android.FixtureAddTextFile("frameworks/base/native/foo.rs", ""),
				android.FixtureAddTextFile("frameworks/base/native/Android.bp", `
					rust_ffi_shared {
						name: "`+tc.module+`",
						crate_name: "fixture",
						stem: "libfixture",
						srcs: ["foo.rs"],
						clippy_lints: "`+lints+`",
						host_supported: true,
					}
				`),
			).RunTest(t)
			for _, variant := range []string{"android_arm64_armv8-a_shared", "linux_glibc_x86_64_shared"} {
				module := result.ModuleForTests(tc.module, variant)
				want := tc.deviceClippy
				if variant == "linux_glibc_x86_64_shared" {
					want = tc.lints != "none"
				}
				if got := module.MaybeRule("clippy").Rule != nil; got != want {
					t.Errorf("%s: clippy=%t, want %t", variant, got, want)
				}
				compile := module.Rule("rustc") // Type checking/code generation remains mandatory.
				gate := false
				if lint := module.MaybeRule("clippy"); lint.Rule != nil {
					for _, input := range compile.Implicits {
						gate = gate || input.String() == lint.Output.String()
					}
				}
				wantGate := tc.deviceGate
				if variant == "linux_glibc_x86_64_shared" {
					wantGate = want
				}
				if gate != wantGate {
					t.Errorf("%s: clippy gates rustc=%t, want %t", variant, gate, wantGate)
				}
			}
		})
	}
}
