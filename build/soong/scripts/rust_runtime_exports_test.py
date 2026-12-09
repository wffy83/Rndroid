#!/usr/bin/env python3
# Copyright 2026 The Android Open Source Project
# SPDX-License-Identifier: Apache-2.0

import pathlib
import os
import re
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import rust_runtime_exports as exports


class RuntimeExportsTest(unittest.TestCase):
    def test_sdk_metadata_data_and_weak_imports(self):
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            original = root / "original.map"
            original.write_text("{ global: native_sdk; native_used; native_weak; rust_metadata_root; "
                                "_Rused; _Rdata; _Rpreemptible; _Rduplicate; _Runused; local: *; };")
            rsp = root / "original.rsp"
            rsp.write_text("-Wl,--whole-archive\nobjects.a\n-Wl,--no-whole-archive\n-Wl,--version-script=" + str(original) + "\n")
            with mock.patch("subprocess.run") as nm:
                nm.return_value.stdout = (
                    "consumer.so:\n_Rused U 0 0\n_Rdata v 0 0\n_Roptional w 0 0\n"
                    "_Rduplicate D 10 8\n_Rfrom_other_library U 0 0\n"
                    "native_sdk D 16 8\nnative_used U 0 0\nnative_weak w 0 0\n")
                imports = exports.imported_symbols("nm", ["consumer.so"])
            with mock.patch("subprocess.Popen") as readelf:
                output = readelf.return_value.__enter__.return_value
                output.stdout = ["00000100  R_X86_64_GLOB_DAT  _Rpreemptible + 0\n"]
                output.wait.return_value = 0
                needed = exports.rust_references("readelf", ["consumer.so"], imports)
            out = root / "runtime.rsp"
            self.assertEqual(exports.runtime_rsp(rsp, out, needed), (9, 7))
            retained = exports.export_names(pathlib.Path(str(out) + ".version_script").read_text())
            self.assertEqual(retained, [
                "_Rdata", "_Rpreemptible", "_Rused", "native_sdk", "native_used", "native_weak", "rust_metadata_root"])
            self.assertIn("objects.a", out.read_text())
            self.assertNotIn(str(original), out.read_text())
            self.assertIn("_Runused", original.read_text())
            times = (out.stat().st_mtime_ns, pathlib.Path(str(out) + ".version_script").stat().st_mtime_ns)
            exports.runtime_rsp(rsp, out, needed)
            self.assertEqual(times, (out.stat().st_mtime_ns, pathlib.Path(str(out) + ".version_script").stat().st_mtime_ns))
            self.assertEqual(exports.runtime_rsp(rsp, out, needed, imports), (9, 6))
            retained = exports.export_names(pathlib.Path(str(out) + ".version_script").read_text())
            self.assertEqual(retained, [
                "_Rdata", "_Rpreemptible", "_Rused", "native_used", "native_weak", "rust_metadata_root"])

    def test_unrecognized_script_is_rejected(self):
        with self.assertRaises(ValueError):
            exports.export_names("{ global: *; local: _R*; };")

    def test_no_rust_consumers_still_preserves_sdk(self):
        self.assertEqual(exports.imported_symbols("unused", []), set())

    def test_rust_metadata_and_runtime_links(self):
        tree = pathlib.Path(__file__).resolve().parents[3]
        version = re.search(r'RustDefaultVersion\s*=\s*"([^"]+)"',
                            (tree / "build/soong/rust/config/global.go").read_text()).group(1)
        rustc = pathlib.Path(os.environ.get("RUSTC", tree / "prebuilts/rust/linux-x86" / version / "bin/rustc"))
        clang = tree / "prebuilts/clang/host/linux-x86/clang-r487747c/bin/clang++"
        nm = clang.with_name("llvm-nm")
        if not rustc.exists() or not clang.exists():
            self.skipTest("in-tree Rust/Clang toolchains are unavailable")
        with tempfile.TemporaryDirectory(prefix="rust-runtime-exports.") as directory:
            root = pathlib.Path(directory)
            full, runtime, temp = (root / x for x in ("full", "runtime", "tmp"))
            for path in (full, runtime, temp):
                path.mkdir()
            (root / "owner.rs").write_text(
                "pub static FIRST:u8=17;pub static SECOND:u8=17;\n"
                "#[inline(never)] pub fn inner(x:u64)->u64{x+1}\n"
                "#[inline(never)] pub fn unused(x:u64)->u64{x+99}\n")
            (root / "root.rs").write_text(
                "extern crate owner;\n"
                "pub static COUNT:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);\n"
                "#[inline(never)] pub fn cross(x:u64)->u64{owner::inner(x)}\n"
                "#[inline(never)] pub fn generic<T:Copy>(x:T)->T{x}\n"
                "#[inline(never)] pub fn allocating(x:&str)->String{x.to_owned()}\n"
                "pub fn first()->&'static u8{&owner::FIRST}\n"
                "pub fn second()->&'static u8{&owner::SECOND}\n"
                "#[no_mangle] pub extern \"C\" fn native_entry(x:u64)->u64{generic(cross(x))}\n"
                "#[no_mangle] pub extern \"C\" fn native_unused(x:u64)->u64{x+44}\n")
            (root / "consumer.rs").write_text(
                "extern crate root;\n"
                "extern \"C\" { fn native_archive(x:u64)->u64; fn native_versioned(x:u64)->u64; }\n"
                "fn main(){root::COUNT.store(7,std::sync::atomic::Ordering::SeqCst);"
                "assert_eq!(root::cross(3),4);assert_eq!(root::generic(9u64),9);"
                "assert_eq!(root::native_entry(5),6);"
                "unsafe{assert_eq!(native_archive(5),15);assert_eq!(native_versioned(5),25);}"
                "assert_eq!(root::allocating(\"heap\"),\"heap\");"
                "assert!(!std::ptr::eq(root::first(),root::second()));"
                "assert_eq!(root::COUNT.load(std::sync::atomic::Ordering::SeqCst),7);}\n")
            env = dict(os.environ, AR=str(clang.with_name("llvm-ar")), TMPDIR=str(temp))

            def run(*args):
                if args[0] == rustc:
                    args = (args[0], "-Csymbol-mangling-version=v0", "-Cllvm-args=-addrsig", *args[1:])
                elif args[0] == clang:
                    args = (args[0], "-Wl,--undefined-version", "-Wl,--no-undefined", *args[1:])
                result = subprocess.run([str(x) for x in args], env=env, text=True,
                                        stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                self.assertEqual(result.returncode, 0, result.stderr)
                return result.stdout

            run(rustc, "--crate-type=rlib", "--crate-name=owner", "-Copt-level=2",
                root / "owner.rs", "-o", full / "libowner.rlib")
            rsp = full / "root.rsp"
            run(rustc, "--crate-type=dylib", "--crate-name=root", "-Copt-level=2",
                "-Cprefer-dynamic", "-Clinker=" + str(tree / "build/soong/scripts/mkcratersp.py"),
                "--extern", "owner=" + str(full / "libowner.rlib"), root / "root.rs", "-o", rsp)
            archive_source = root / "archive.cc"
            archive_source.write_text('extern "C" unsigned long native_archive(unsigned long x){return x+10;}\n'
                                      'extern "C" unsigned long native_versioned(unsigned long x){return x+20;}\n'
                                      'extern "C" unsigned long native_archive_unused(unsigned long x){return x+30;}\n')
            archive_object = root / "archive.o"
            run(clang, "-fPIC", "-c", archive_source, "-o", archive_object)
            extra_map = root / "sdk.map"
            extra_map.write_text("VERSION { TEST_VERSION { global: native_versioned; }; }\n"
                                 "# Archive symbols do not occur in rustc's generated map.\n"
                                 "VERSION { { global: native_archive; native_archive_unused; }; }\n")
            run(clang, "-shared", "-Wl,-soname,libroot.so", "-o", full / "libroot.so", "@" + str(rsp),
                archive_object, "-Wl,-T," + str(extra_map))
            self.assertIn("libstd-", run(clang.with_name("llvm-readelf"), "-d", full / "libroot.so"))
            run(rustc, "-Copt-level=2", "-Cprefer-dynamic", "--extern",
                "root=" + str(full / "libroot.so"), "-Ldependency=" + str(full),
                root / "consumer.rs", "-o", root / "consumer")
            readelf = clang.with_name("llvm-readelf")
            consumers = root / "consumers.rsp"
            consumers.write_text(str(root / "consumer"))
            command = (
                sys.executable, tree / "build/soong/scripts/rust_runtime_exports.py",
                "--nm", nm, "--readelf", readelf, "--rsp", rsp, "--consumers", consumers,
                "--extra-map", extra_map,
            )
            runtime_rsp = runtime / "root.rsp"
            run(*command, "--out", runtime_rsp)
            rust_only = exports.export_names(pathlib.Path(str(runtime_rsp) + ".version_script").read_text())
            self.assertIn("native_unused", rust_only)
            self.assertFalse(any("unused" in name for name in rust_only if name.startswith("_R")))
            run(*command, "--out", runtime_rsp, "--trim-c")
            run(clang, "-shared", "-Wl,--gc-sections", "-Wl,--icf=safe",
                "-Wl,-soname,libroot.so", "-o", runtime / "libroot.so", "@" + str(runtime_rsp), archive_object)
            original = run(nm, "-D", "--defined-only", "--demangle", full / "libroot.so")
            installed = run(nm, "-D", "--defined-only", "--demangle", runtime / "libroot.so")
            self.assertIn("owner::unused", original)
            self.assertNotIn("owner::unused", installed)
            self.assertNotIn("owner::unused", run(nm, "--defined-only", "--demangle", runtime / "libroot.so"))
            self.assertIn("native_entry", installed)
            self.assertIn("native_archive", installed)
            self.assertIn("native_versioned@@TEST_VERSION", installed)
            self.assertIn("native_archive_unused", original)
            self.assertNotIn("native_archive_unused", installed)
            self.assertIn("native_unused", original)
            self.assertNotIn("native_unused", installed)
            libdir = run(rustc, "--print", "target-libdir").strip()
            env["LD_LIBRARY_PATH"] = str(runtime) + ":" + libdir
            run(root / "consumer")


if __name__ == "__main__":
    unittest.main()
