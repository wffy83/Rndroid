// Copyright 2019 The Android Open Source Project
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
	"strings"
	"testing"

	"android/soong/android"
)

func TestNativeAndroidFastDebug(t *testing.T) {
	for _, tc := range []struct {
		name, dir, module, setting string
		native, want               bool
	}{
		{"server", "frameworks/base/services/core/native/system_server", "libnative_system_server_image", "debug", true, true},
		{"framework", "frameworks/base/core/native/framework", "libnative_framework", "debug", true, true},
		{"libcore", "libcore/native/core_oj", "libnative_core_oj", "debug", true, true},
		{"icu", "external/icu/android_icu4j", "libnative_icu_binary", "debug", true, true},
		{"app", "packages/apps/Launcher3/native", "libnative_launcher3", "debug", true, true},
		{"binary", "frameworks/base/cmds/app_process/native", "native_process_launcher64", "debug", true, true},
		{"default-release", "frameworks/base/core/native/framework", "libnative_framework", "", true, false},
		{"explicit-release", "frameworks/base/core/native/framework", "libnative_framework", "release", true, false},
		{"reference", "frameworks/base/core/native/framework", "libnative_framework", "debug", false, false},
		{"third-party-dependency", "external/rust/crates/native-tls", "libnative_tls", "debug", true, false},
		{"mature-rust-dependency", "frameworks/native/libs/binder/rust", "libbinder_rs", "debug", true, false},
		{"bluetooth-shim", "packages/modules/Bluetooth/system/gd/rust/shim", "libbt_shim_ffi", "debug", true, false},
		{"vendor-rust", "hardware/vendor/native", "libnative_vendor", "debug", true, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			result := android.GroupFixturePreparers(
				prepareForRustTest,
				rustMockedFiles.AddToFixture(),
				android.FixtureMergeEnv(map[string]string{
					"NATIVE_ANDROID_BUILD_MODE": tc.setting,
				}),
				android.FixtureModifyProductVariables(func(variables android.FixtureProductVariables) {
					variables.VendorVars = map[string]map[string]string{
						"native_android": {"enabled": map[bool]string{false: "false", true: "true"}[tc.native]},
					}
				}),
				android.FixtureAddTextFile(tc.dir+"/foo.rs", ""),
				android.FixtureAddTextFile(tc.dir+"/Android.bp", `
					rust_ffi_shared {
						name: "`+tc.module+`",
						crate_name: "fixture",
					stem: "libfixture",
						srcs: ["foo.rs"],
						host_supported: true,
					}
				`),
			).RunTest(t)
			for _, variant := range []string{"android_arm64_armv8-a_shared", "linux_glibc_x86_64_shared"} {
				flags := result.ModuleForTests(tc.module, variant).Rule("rustc").Args["rustcFlags"]
				want := tc.want && strings.HasPrefix(variant, "android_")
				for _, flag := range []string{"-Copt-level=0", "-Clto=off", "-Ccodegen-units=256"} {
					if strings.Contains(flags, flag) != want {
						t.Errorf("%s: flag %q present = %t, want %t", variant, flag, !want, want)
					}
				}
				if want {
					for _, forbidden := range []string{"-C opt-level=3", "-C lto=thin", "-Zdylib-lto", "-Cllvm-args=-enable-machine-outliner"} {
						if strings.Contains(flags, forbidden) {
							t.Errorf("%s: debug still contains %s", variant, forbidden)
						}
					}
					for _, retained := range []string{"-Cdebug-assertions=off", "-C overflow-checks=on", "-C force-unwind-tables=yes"} {
						if !strings.Contains(flags, retained) {
							t.Errorf("%s: missing retained policy %s", variant, retained)
						}
					}
				}
			}
		})
	}
}

func TestNativeAndroidDebugKeepsCppFlags(t *testing.T) {
	var releaseFlags string
	for _, mode := range []string{"release", "debug"} {
		result := android.GroupFixturePreparers(
			prepareForRustTest,
			rustMockedFiles.AddToFixture(),
			android.FixtureMergeEnv(map[string]string{"NATIVE_ANDROID_BUILD_MODE": mode}),
			android.FixtureModifyProductVariables(func(variables android.FixtureProductVariables) {
				variables.VendorVars = map[string]map[string]string{"native_android": {"enabled": "true"}}
			}),
			android.FixtureAddTextFile("frameworks/base/native/foo.cc", ""),
			android.FixtureAddTextFile("frameworks/base/native/Android.bp", `
                cc_library_shared {
                    name: "libnative_cpp_fixture",
                    srcs: ["foo.cc"],
                }
            `),
		).RunTest(t)
		flags := result.ModuleForTests("libnative_cpp_fixture", "android_arm64_armv8-a_shared").Rule("cc").Args["cFlags"]
		if mode == "release" {
			releaseFlags = flags
		} else if flags != releaseFlags {
			t.Errorf("Rust debug mode changed C++ flags:\nrelease=%s\ndebug=%s", releaseFlags, flags)
		}
	}
}

func TestNativeAndroidSizeOptimization(t *testing.T) {
	for _, tc := range []struct {
		name, dir, module, size, mode string
		native, want                  bool
	}{
		{"server", "frameworks/base/services/core/native/system_server", "libnative_system_server_image", "true", "release", true, true},
		{"server-x86", "frameworks/base/services/core/native/system_server", "libnative_system_server_image", "true", "release", true, true},
		{"framework", "frameworks/base/core/native/framework", "libnative_framework", "true", "release", true, true},
		{"framework-x86", "frameworks/base/core/native/framework", "libnative_framework", "true", "release", true, true},
		{"service-rlib", "frameworks/base/services/core/native/activitymanager", "libnative_activity_manager_service", "true", "release", true, true},
		{"framework-rlib", "frameworks/base/core/native/view", "libnative_view", "true", "release", true, true},
		{"app", "packages/apps/Launcher3/native", "libnative_launcher3", "true", "release", true, true},
		{"app-x86", "packages/apps/Launcher3/native", "libnative_launcher3", "true", "release", true, true},
		{"libcore", "libcore/native/core_oj", "libnative_core_oj", "true", "release", true, true},
		{"icu", "external/icu/android_icu4j", "libnative_icu_binary", "true", "release", true, true},
		{"default", "frameworks/base/core/native/framework", "libnative_framework", "", "", true, true},
		{"disabled", "frameworks/base/core/native/framework", "libnative_framework", "false", "release", true, false},
		{"fast", "frameworks/base/core/native/framework", "libnative_framework", "true", "debug", true, false},
		{"reference", "frameworks/base/core/native/framework", "libnative_framework", "true", "release", false, false},
		{"third-party", "external/rust/crates/native-tls", "libnative_tls", "true", "release", true, false},
		{"mature", "frameworks/native/libs/binder/rust", "libbinder_rs", "true", "release", true, false},
		{"vendor", "hardware/vendor/native", "libnative_vendor", "true", "release", true, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			moduleType, suffix, level := "rust_ffi_shared", "shared", "s"
			if tc.name == "framework" || tc.name == "framework-x86" || tc.name == "libcore" {
				moduleType, suffix, level = "rust_library_dylib", "dylib", "2"
			}
			if tc.name == "service-rlib" || tc.name == "framework-rlib" {
				moduleType, suffix = "rust_library_rlib", "rlib_dylib-std"
				if tc.name == "framework-rlib" {
					level = "2"
				}
			}
			result := android.GroupFixturePreparers(
				prepareForRustTest,
				rustMockedFiles.AddToFixture(),
				android.FixtureMergeEnv(map[string]string{
					"NATIVE_ANDROID_BUILD_MODE": tc.mode,
					"NATIVE_ANDROID_SIZE_OPT":   tc.size,
				}),
				android.FixtureModifyProductVariables(func(variables android.FixtureProductVariables) {
					variables.VendorVars = map[string]map[string]string{
						"native_android": {"enabled": map[bool]string{false: "false", true: "true"}[tc.native]},
					}
				}),
				android.FixtureModifyConfig(func(config android.Config) {
					if strings.HasSuffix(tc.name, "-x86") {
						config.Targets[android.Android] = []android.Target{{
							Os: android.Android, Arch: android.Arch{ArchType: android.X86_64, Abi: []string{"x86_64"}},
						}}
					}
				}),
				android.FixtureAddTextFile(tc.dir+"/foo.rs", ""),
				android.FixtureAddTextFile(tc.dir+"/Android.bp", `
					`+moduleType+` {
						name: "`+tc.module+`",
						crate_name: "fixture",
						stem: "libfixture",
						srcs: ["foo.rs"],
						host_supported: true,
					}
				`),
			).RunTest(t)
			deviceVariant := "android_arm64_armv8-a_" + suffix
			if strings.HasSuffix(tc.name, "-x86") {
				deviceVariant = "android_x86_64_" + suffix
			}
			for _, variant := range []string{deviceVariant, "linux_glibc_x86_64_" + suffix} {
				flags := result.ModuleForTests(tc.module, variant).Rule("rustc").Args["rustcFlags"]
				want := tc.want && strings.HasPrefix(variant, "android_")
				if strings.Contains(flags, "-Copt-level="+level) != want {
					t.Errorf("%s: size optimization flag does not match scope: %s", variant, flags)
				}
				wantFatLto := want && suffix != "rlib_dylib-std"
				if strings.Contains(flags, "-Cllvm-args=-addrsig") != want {
					t.Errorf("%s: address significance flag does not match Native size scope: %s", variant, flags)
				}
				if strings.Contains(flags, "-Clto=fat") != wantFatLto {
					t.Errorf("%s: artifact LTO flag does not match scope: %s", variant, flags)
				}
				if strings.Contains(flags, "-Cllvm-args=-inlinehint-threshold=50") != (want && level == "s") {
					t.Errorf("%s: inline hint budget does not match size-oriented scope: %s", variant, flags)
				}
				wantOutliner := wantFatLto && strings.HasPrefix(variant, "android_x86_64_")
				wantTunedCore := wantOutliner && (tc.module == "libnative_framework" || tc.module == "libnative_system_server_image")
				for _, check := range []struct {
					flag string
					want bool
				}{
					{"-Cllvm-args=-enable-machine-outliner=always", wantOutliner},
					{"-Cllvm-args=-outliner-benefit-threshold=16", wantTunedCore},
					{"-Cllvm-args=-outliner-benefit-threshold=64", wantOutliner && !wantTunedCore},
					{"-Zdebug-info-for-profiling=no", wantTunedCore},
				} {
					if strings.Contains(flags, check.flag) != check.want {
						t.Errorf("%s: unexpected %s setting: %s", variant, check.flag, flags)
					}
				}
				stripArgs := result.ModuleForTests(tc.module, variant).MaybeRule("strip").Args["args"]
				if strings.Contains(stripArgs, "--mini-debug-info-block-size=8192") != wantFatLto {
					t.Errorf("%s: mini-debug block size does not match Native artifact scope: %s", variant, stripArgs)
				}
				if want {
					for _, forbidden := range []string{"-Clto=off", "-Ccodegen-units=256", "-Coverflow-checks=off", "-Cpanic=unwind"} {
						if strings.Contains(flags, forbidden) {
							t.Errorf("%s: size profile changed release policy: %s", variant, forbidden)
						}
					}
				}
			}
		})
	}
}

// Test that feature flags are being correctly generated.
func TestFeaturesToFlags(t *testing.T) {
	ctx := testRust(t, `
		rust_library_host_dylib {
			name: "libfoo",
			srcs: ["foo.rs"],
			crate_name: "foo",
			features: [
				"fizz",
				"buzz"
			],
		}`)

	libfooDylib := ctx.ModuleForTests("libfoo", "linux_glibc_x86_64_dylib").Rule("rustc")

	if !strings.Contains(libfooDylib.Args["rustcFlags"], "cfg 'feature=\"fizz\"'") ||
		!strings.Contains(libfooDylib.Args["rustcFlags"], "cfg 'feature=\"buzz\"'") {
		t.Fatalf("missing fizz and buzz feature flags for libfoo dylib, rustcFlags: %#v", libfooDylib.Args["rustcFlags"])
	}
}

// Test that cfgs flags are being correctly generated.
func TestCfgsToFlags(t *testing.T) {
	ctx := testRust(t, `
		rust_library_host {
			name: "libfoo",
			srcs: ["foo.rs"],
			crate_name: "foo",
			cfgs: [
				"std",
				"cfg1=\"one\""
			],
		}`)

	libfooDylib := ctx.ModuleForTests("libfoo", "linux_glibc_x86_64_dylib").Rule("rustc")

	if !strings.Contains(libfooDylib.Args["rustcFlags"], "cfg 'std'") ||
		!strings.Contains(libfooDylib.Args["rustcFlags"], "cfg 'cfg1=\"one\"'") {
		t.Fatalf("missing std and cfg1 flags for libfoo dylib, rustcFlags: %#v", libfooDylib.Args["rustcFlags"])
	}
}

// Test that we reject multiple source files.
func TestEnforceSingleSourceFile(t *testing.T) {

	singleSrcError := "srcs can only contain one path for a rust file and source providers prefixed by \":\""

	// Test libraries
	testRustError(t, singleSrcError, `
		rust_library_host {
			name: "foo-bar-library",
			srcs: ["foo.rs", "src/bar.rs"],
		}`)

	// Test binaries
	testRustError(t, singleSrcError, `
			rust_binary_host {
				name: "foo-bar-binary",
				srcs: ["foo.rs", "src/bar.rs"],
			}`)

	// Test proc_macros
	testRustError(t, singleSrcError, `
		rust_proc_macro {
			name: "foo-bar-proc-macro",
			srcs: ["foo.rs", "src/bar.rs"],
		}`)

	// Test prebuilts
	testRustError(t, singleSrcError, `
		rust_prebuilt_dylib {
			name: "foo-bar-prebuilt",
			srcs: ["liby.so", "libz.so"],
		  host_supported: true,
		}`)
}

// Test that we reject _no_ source files.
func TestEnforceMissingSourceFiles(t *testing.T) {

	singleSrcError := "srcs must not be empty"

	// Test libraries
	testRustError(t, singleSrcError, `
		rust_library_host {
			name: "foo-bar-library",
			crate_name: "foo",
		}`)

	// Test binaries
	testRustError(t, singleSrcError, `
		rust_binary_host {
			name: "foo-bar-binary",
			crate_name: "foo",
		}`)

	// Test proc_macros
	testRustError(t, singleSrcError, `
		rust_proc_macro {
			name: "foo-bar-proc-macro",
			crate_name: "foo",
		}`)

	// Test prebuilts
	testRustError(t, singleSrcError, `
		rust_prebuilt_dylib {
			name: "foo-bar-prebuilt",
			crate_name: "foo",
		  host_supported: true,
		}`)
}

// Test environment vars for Cargo compat are set.
func TestCargoCompat(t *testing.T) {
	ctx := testRust(t, `
		rust_binary {
			name: "fizz",
			srcs: ["foo.rs"],
			crate_name: "foo",
			cargo_env_compat: true,
			cargo_pkg_version: "1.0.0"
		}`)

	fizz := ctx.ModuleForTests("fizz", "android_arm64_armv8-a").Rule("rustc")

	if !strings.Contains(fizz.Args["envVars"], "CARGO_BIN_NAME=fizz") {
		t.Fatalf("expected 'CARGO_BIN_NAME=fizz' in envVars, actual envVars: %#v", fizz.Args["envVars"])
	}
	if !strings.Contains(fizz.Args["envVars"], "CARGO_CRATE_NAME=foo") {
		t.Fatalf("expected 'CARGO_CRATE_NAME=foo' in envVars, actual envVars: %#v", fizz.Args["envVars"])
	}
	if !strings.Contains(fizz.Args["envVars"], "CARGO_PKG_VERSION=1.0.0") {
		t.Fatalf("expected 'CARGO_PKG_VERSION=1.0.0' in envVars, actual envVars: %#v", fizz.Args["envVars"])
	}
}

func TestInstallDir(t *testing.T) {
	ctx := testRust(t, `
		rust_library_dylib {
			name: "libfoo",
			srcs: ["foo.rs"],
			crate_name: "foo",
		}
		rust_binary {
			name: "fizzbuzz",
			srcs: ["foo.rs"],
		}`)

	install_path_lib64 := ctx.ModuleForTests("libfoo",
		"android_arm64_armv8-a_dylib").Module().(*Module).compiler.(*libraryDecorator).path.String()
	install_path_lib32 := ctx.ModuleForTests("libfoo",
		"android_arm_armv7-a-neon_dylib").Module().(*Module).compiler.(*libraryDecorator).path.String()
	install_path_bin := ctx.ModuleForTests("fizzbuzz",
		"android_arm64_armv8-a").Module().(*Module).compiler.(*binaryDecorator).path.String()

	if !strings.HasSuffix(install_path_lib64, "system/lib64/libfoo.dylib.so") {
		t.Fatalf("unexpected install path for 64-bit library: %#v", install_path_lib64)
	}
	if !strings.HasSuffix(install_path_lib32, "system/lib/libfoo.dylib.so") {
		t.Fatalf("unexpected install path for 32-bit library: %#v", install_path_lib32)
	}
	if !strings.HasSuffix(install_path_bin, "system/bin/fizzbuzz") {
		t.Fatalf("unexpected install path for binary: %#v", install_path_bin)
	}
}

func TestLints(t *testing.T) {

	bp := `
		// foo uses the default value of lints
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
			lints: "android",
		}
		// foobar explicitly disable all lints
		rust_library {
			name: "libfoobar",
			srcs: ["foo.rs"],
			crate_name: "foobar",
			lints: "none",
		}`

	var lintTests = []struct {
		modulePath string
		fooFlags   string
	}{
		{"", "${config.RustDefaultLints}"},
		{"external/", "${config.RustAllowAllLints}"},
		{"hardware/", "${config.RustVendorLints}"},
	}

	for _, tc := range lintTests {
		t.Run("path="+tc.modulePath, func(t *testing.T) {

			result := android.GroupFixturePreparers(
				prepareForRustTest,
				// Test with the blueprint file in different directories.
				android.FixtureAddTextFile(tc.modulePath+"Android.bp", bp),
			).RunTest(t)

			r := result.ModuleForTests("libfoo", "android_arm64_armv8-a_dylib").MaybeRule("rustc")
			android.AssertStringDoesContain(t, "libfoo flags", r.Args["rustcFlags"], tc.fooFlags)

			r = result.ModuleForTests("libbar", "android_arm64_armv8-a_dylib").MaybeRule("rustc")
			android.AssertStringDoesContain(t, "libbar flags", r.Args["rustcFlags"], "${config.RustDefaultLints}")

			r = result.ModuleForTests("libfoobar", "android_arm64_armv8-a_dylib").MaybeRule("rustc")
			android.AssertStringDoesContain(t, "libfoobar flags", r.Args["rustcFlags"], "${config.RustAllowAllLints}")
		})
	}
}

// Test that devices are linking the stdlib dynamically
func TestStdDeviceLinkage(t *testing.T) {
	ctx := testRust(t, `
		rust_binary {
			name: "fizz",
			srcs: ["foo.rs"],
		}
		rust_library {
			name: "libfoo",
			srcs: ["foo.rs"],
			crate_name: "foo",
		}`)
	fizz := ctx.ModuleForTests("fizz", "android_arm64_armv8-a").Module().(*Module)
	fooRlib := ctx.ModuleForTests("libfoo", "android_arm64_armv8-a_rlib_dylib-std").Module().(*Module)
	fooDylib := ctx.ModuleForTests("libfoo", "android_arm64_armv8-a_dylib").Module().(*Module)

	if !android.InList("libstd", fizz.Properties.AndroidMkDylibs) {
		t.Errorf("libstd is not linked dynamically for device binaries")
	}
	if !android.InList("libstd", fooRlib.Properties.AndroidMkDylibs) {
		t.Errorf("libstd is not linked dynamically for rlibs")
	}
	if !android.InList("libstd", fooDylib.Properties.AndroidMkDylibs) {
		t.Errorf("libstd is not linked dynamically for dylibs")
	}
}

// Ensure that manual link flags are disallowed.
func TestManualLinkageRejection(t *testing.T) {
	// rustc flags
	testRustError(t, ".* cannot be manually specified", `
		rust_binary {
			name: "foo",
			srcs: [
				"foo.rs",
			],
			flags: ["-lbar"],
		}
	`)
	testRustError(t, ".* cannot be manually specified", `
		rust_binary {
			name: "foo",
			srcs: [
				"foo.rs",
			],
			flags: ["--extern=foo"],
		}
	`)
	testRustError(t, ".* cannot be manually specified", `
		rust_binary {
			name: "foo",
			srcs: [
				"foo.rs",
			],
			flags: ["-Clink-args=foo"],
		}
	`)
	testRustError(t, ".* cannot be manually specified", `
		rust_binary {
			name: "foo",
			srcs: [
				"foo.rs",
			],
			flags: ["-C link-args=foo"],
		}
	`)
	testRustError(t, ".* cannot be manually specified", `
		rust_binary {
			name: "foo",
			srcs: [
				"foo.rs",
			],
			flags: ["-L foo/"],
		}
	`)

	// lld flags
	testRustError(t, ".* cannot be manually specified", `
		rust_binary {
			name: "foo",
			srcs: [
				"foo.rs",
			],
			ld_flags: ["-Wl,-L bar/"],
		}
	`)
	testRustError(t, ".* cannot be manually specified", `
		rust_binary {
			name: "foo",
			srcs: [
				"foo.rs",
			],
			ld_flags: ["-Wl,-lbar"],
		}
	`)
}
