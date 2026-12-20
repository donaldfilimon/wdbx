#!/usr/bin/env python3
"""Check Studio's declared macOS minimum against the actual bundle executables."""
import argparse
import json
import os
from pathlib import Path
import plistlib
import re
import subprocess


def version(value):
    if not isinstance(value, str) or not re.fullmatch(r'[0-9]+\.[0-9]+(?:\.[0-9]+)?', value):
        raise ValueError(f'Invalid macOS minimum {value!r}')
    parts = tuple(map(int, value.split('.')))
    return parts if len(parts) == 3 else (*parts, 0)


def slice_minimum(header):
    """Read the deployment version, never the SDK or a different Apple platform."""
    if not re.search(r'^MH_MAGIC_64\s+.*\bEXECUTE\b', header, re.MULTILINE):
        raise ValueError('Expected a 64-bit Mach-O executable')
    commands = re.split(r'(?m)^Load command \d+\s*$', header)
    builds = [c for c in commands if re.search(r'\bcmd LC_(?:BUILD_VERSION|VERSION_MIN_)', c)]
    if len(builds) != 1:
        raise ValueError('Expected one deployment load command')
    command = builds[0]
    if 'cmd LC_BUILD_VERSION' in command and re.search(r'\bplatform (?:MACOS|1)\b', command):
        field = 'minos'
    elif 'cmd LC_VERSION_MIN_MACOSX' in command:
        field = 'version'
    else:
        raise ValueError('Expected macOS deployment information')
    values = re.findall(rf'(?m)^\s*{field}\s+(\S+)\s*$', command)
    if len(values) != 1:
        raise ValueError(f'Expected one {field} field')
    version(values[0])
    return values[0]


def inspect_executable(path):
    if not path.is_file() or path.is_symlink() or not os.access(path, os.X_OK):
        raise ValueError(f'Missing or invalid executable {path}')
    arches = subprocess.check_output(['/usr/bin/lipo', '-archs', path], text=True).split()
    if not arches:
        raise ValueError(f'No architectures in {path.name}')
    return {
        arch: slice_minimum(subprocess.check_output(
            ['/usr/bin/otool', '-arch', arch, '-hvl', path], text=True,
        ))
        for arch in arches
    }


def check_app(app, *, staged_target=None):
    """Read-only unless the caller supplies an explicit target on a private staging copy."""
    contents = app / 'Contents'
    plist = contents / 'Info.plist'
    if plist.is_symlink():
        raise ValueError('Expected a local Info.plist')
    info = plistlib.loads(plist.read_bytes())
    main = 'wdbx-studio-desktop'
    if info.get('CFBundleExecutable') != main or 'LSMinimumSystemVersionByArchitecture' in info:
        raise ValueError('Expected the Studio executable and one shared macOS minimum')
    declared = info.get('LSMinimumSystemVersion')
    target = declared if staged_target is None else staged_target
    if version(target) < version(declared):
        raise ValueError('A staged target cannot lower the existing macOS minimum')
    binaries = contents / 'Resources/binaries'
    observed = {main: inspect_executable(contents / 'MacOS' / main)}
    for helper in ('llama-server', 'sd-cli'):
        observed[helper] = inspect_executable(binaries / helper)
        missing = observed[main].keys() - observed[helper].keys()
        if missing:
            raise ValueError(f'{helper} missing architectures {sorted(missing)}')
    for name, slices in observed.items():
        for arch, minimum in slices.items():
            if version(minimum) > version(target):
                raise ValueError(
                    f'{name} ({arch}) needs macOS {minimum}, above package minimum {target}. '
                    'Rebuild the helpers with the intended MACOSX_DEPLOYMENT_TARGET.'
                )
    if version(target) > version(declared):
        print(f'Staging package minimum {target} (input {declared})')
        info['LSMinimumSystemVersion'] = target
        plist.write_bytes(plistlib.dumps(info))
    return {'minimum': target, 'executables': observed}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('app', type=Path)
    print(json.dumps(check_app(parser.parse_args().app), indent=2))
