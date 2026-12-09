#!/usr/bin/env python3
#
# Copyright (C) 2023 The Android Open Source Project
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#      http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
#
# Modified for the Native Android port.

"""
This script is used as a replacement for the Rust linker. It converts a linker
command line into a rspfile that can be used during the link phase.
"""

import json
import os
import shutil
import subprocess
import sys

def create_archive(out, objects, archives):
  mricmd = f'create {out}\n'
  for o in objects:
    mricmd += f'addmod {o}\n'
  for a in archives:
    mricmd += f'addlib {a}\n'
  mricmd += 'save\nend\n'
  subprocess.run([os.getenv('AR'), '-M'], encoding='utf-8', input=mricmd, check=True)
  return mricmd

def capture_link_inputs(out, objects, archives, temp_archives):
  # Optional per-output data for one requested build, not a linker policy switch.
  request_path = f'{out}.capture-request.json'
  if not os.path.isfile(request_path):
    return None
  with open(request_path) as f:
    request = json.load(f)
  if request['out'] != out:
    raise ValueError('linker capture request does not match this output')
  capture_dir = request['capture_dir']
  os.makedirs(capture_dir, exist_ok=False)
  record = {'argv': sys.argv[:], 'cwd': os.getcwd(), 'out': out,
            'AR': os.getenv('AR'), 'TMPDIR': os.getenv('TMPDIR'),
            'objects': objects[:], 'regular_archives': archives[:],
            'grouped_temporary_archives': temp_archives[:],
            'temporary_archives': []}
  # Keep every temporary archive separate, in argv order, including repetitions.
  ordinal = 0
  for argument_index, source in enumerate(sys.argv):
    if not source.endswith('.rlib'):
      continue
    tmpdir = os.getenv('TMPDIR')
    within_tmpdir = (tmpdir and os.path.commonpath(
        [os.path.realpath(source), os.path.realpath(tmpdir)]) == os.path.realpath(tmpdir))
    if source not in temp_archives and not within_tmpdir:
      continue
    copy = os.path.join(capture_dir, f'temporary-{ordinal:04d}.rlib')
    shutil.copyfile(source, copy)
    subprocess.run(['cmp', source, copy], check=True)
    members = subprocess.run([os.getenv('AR'), 't', source], check=True,
                             stdout=subprocess.PIPE, encoding='utf-8').stdout
    record['temporary_archives'].append(
        {'ordinal': ordinal, 'argument_index': argument_index, 'source': source,
         'copy': copy, 'members': members, 'grouped_as_temporary': source in temp_archives})
    ordinal += 1
  with open(os.path.join(capture_dir, 'linker-inputs.json'), 'w') as f:
    json.dump(record, f, indent=2)
  return capture_dir, record

objects = []
archives = []
linkdirs = []
libs = []
temp_archives = []
version_script = None

for i, arg in enumerate(sys.argv):
  if arg == '-o':
    out = sys.argv[i+1]
  if arg == '-L':
    linkdirs.append(sys.argv[i+1])
  if arg.startswith('-l') or arg in (
      '-shared', '-Wl,--gc-sections', '-Wl,--no-gc-sections'):
    libs.append(arg)
  # Newer rustc passes Rust dylibs by their full path rather than -lNAME.
  # Keep those inputs for the separate final link, excluding the output path.
  if arg.endswith(('.so', '.dylib')) and sys.argv[i-1] != '-o':
    libs.append(arg)
  if arg.startswith('-Wl,--version-script='):
    version_script = arg[21:]
  if arg[0] == '-':
    continue
  if arg.endswith('.o') or arg.endswith('.rmeta'):
    objects.append(arg)
  if arg.endswith('.rlib'):
    if arg.startswith(os.getenv('TMPDIR')):
      temp_archives.append(arg)
    else:
      archives.append(arg)

capture = capture_link_inputs(out, objects, archives, temp_archives)
whole_mri = create_archive(f'{out}.whole.a', objects, [])
temporary_mri = create_archive(f'{out}.a', [], temp_archives)

with open(out, 'w') as f:
  print(f'-Wl,--whole-archive', file=f)
  print(f'{out}.whole.a', file=f)
  print(f'-Wl,--no-whole-archive', file=f)
  print(f'{out}.a', file=f)
  for a in archives:
    print(a, file=f)
  for linkdir in linkdirs:
    print(f'-L{linkdir}', file=f)
  for l in libs:
    print(l, file=f)
  if version_script:
    shutil.copyfile(version_script, f'{out}.version_script')
    print(f'-Wl,--version-script={out}.version_script', file=f)

if capture:
  capture_dir, record = capture
  # These are the exact archives and rsp just produced by the existing grouping.
  # Record source boundaries; do not remove or coalesce any member by basename.
  record['whole_archive_mri'] = whole_mri
  record['temporary_archive_mri'] = temporary_mri
  for suffix in ('.whole.a', '.a', ''):
    source = out + suffix
    copy = os.path.join(capture_dir, 'result' + suffix)
    shutil.copyfile(source, copy)
    subprocess.run(['cmp', source, copy], check=True)
  if version_script:
    shutil.copyfile(f'{out}.version_script',
                    os.path.join(capture_dir, 'version_script'))
  with open(os.path.join(capture_dir, 'linker-inputs.json'), 'w') as f:
    json.dump(record, f, indent=2)
