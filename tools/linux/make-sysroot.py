#!/usr/bin/env python3
"""Builds a Debian 11 (bullseye) sysroot for rdil's Linux builds, without root
(DIL's tools/linux/make-sysroot.py).

    tools/linux/make-sysroot.py x86_64|aarch64 [--dest DIR] [--qemu] [--runtime]

Downloads the .debs from deb.debian.org, checks their SHA-256 against the Packages
index, and unpacks them with `dpkg -x` into ~/.cache/rdil/sysroot-<arch>. An rdil
app links only glibc's libraries (everything else is dlopen'ed), so the sysroot is
glibc 2.31 and the headers of the libraries the host loads at run time, which the
hand-written bindings are checked against.

--qemu also downloads qemu-user-static and unpacks qemu-aarch64-static into
~/.cache/rdil/tools/ (for x86_64 hosts running aarch64 builds).
--runtime adds the libraries an aarch64 build needs to run under qemu.
"""
import argparse
import hashlib
import lzma
import os
import re
import shutil
import subprocess
import sys
import urllib.error
import urllib.request

ROOT = os.path.expanduser('~/.cache/rdil')
CACHE = os.path.join(ROOT, 'debs')
MIRRORS = [('https://deb.debian.org/debian', 'bullseye', 'main'),
           ('https://deb.debian.org/debian', 'bullseye-updates', 'main')]
# (No bullseye-security: its LTS ended in 2026, and 11.11, the last point release,
# folded the security fixes into the main pool.)
DEBARCH = {'x86_64': 'amd64', 'aarch64': 'arm64'}

# What is unpacked. Dependencies are followed only through the names matched by FOLLOW.
WANTED = [
    'libc6', 'libc6-dev', 'libc-dev-bin', 'linux-libc-dev', 'libcrypt1', 'libcrypt-dev',
    'libgcc-s1', 'libgcc-10-dev', 'gcc-10-base', 'libstdc++6', 'libstdc++-10-dev',
    'libwayland-dev', 'libwayland-client0', 'libwayland-cursor0', 'libwayland-egl1',
    'libxkbcommon-dev', 'libxkbcommon-x11-dev',
    'libx11-dev', 'libx11-xcb-dev', 'libxcb1-dev', 'libxcb-xkb-dev', 'libxi-dev', 'libxext-dev', 'libxfixes-dev', 'libxcursor-dev',
    'libxrandr-dev', 'libxrender-dev', 'x11proto-dev', 'libxau-dev', 'libxdmcp-dev',
    'libegl-dev', 'libgl-dev', 'libgles-dev', 'libglx-dev', 'libopengl-dev', 'libglvnd-dev',
    'libvulkan-dev', 'libfontconfig1-dev', 'libfreetype-dev', 'libdbus-1-dev', 'wayland-protocols',
]
# --runtime: what an aarch64 build needs to *run* under qemu-user (decision 4): the libraries the host dlopen()s
# and Mesa's software drivers (llvmpipe, lavapipe), with every dependency followed.
RUNTIME = [
    'libegl1', 'libegl-mesa0', 'libgl1', 'libgles2', 'libglx-mesa0', 'libgl1-mesa-dri', 'libgbm1',
    'libwayland-client0', 'libwayland-cursor0', 'libwayland-egl1', 'libxkbcommon0', 'libxkbcommon-x11-0',
    'libx11-6', 'libx11-xcb1', 'libxi6', 'libfontconfig1', 'fonts-dejavu-core', 'libvulkan1', 'mesa-vulkan-drivers',
    'libcurl4',
]
RUNTIME_SKIP = re.compile(r'^(debconf.*|dpkg|perl.*|python.*|libpython.*|init-system-helpers|lsb-base|systemd.*|'
                          r'adduser|passwd|login|mount|util-linux|coreutils|bash|dash|sensible-utils|ucf|x11-common|'
                          r'fontconfig-config|libc-bin|tzdata|readline-common|install-info)$')
FOLLOW = re.compile(r'^(libc6|libc6-dev|libc-dev-bin|linux-libc-dev|libcrypt.*|libgcc.*|gcc-10-base|libstdc\+\+.*|.*-dev|x11proto-dev)$')
SKIP = re.compile(r'^(debconf.*|dpkg.*|perl.*|python.*|libpython.*|libpng.*|zlib1g.*|libbrotli.*|libssl.*|libkrb5.*|'
                  r'libldap.*|libnghttp2.*|libidn2.*|libpsl.*|librtmp.*|libssh2.*|libzstd.*|libgnutls.*|'
                  r'libexpat1-dev|libbz2.*|libgraphite2.*|libharfbuzz.*|libglib2.*|libsystemd.*|libpcre.*|'
                  r'libuuid.*|libgcrypt.*|libpthread-stubs0-dev|libffi.*|libxml2.*|libicu.*|pkg-config|pkgconf.*)$')


def fetch(url, dest=None):
    if dest and os.path.exists(dest):
        return dest
    print('  get', url, file=sys.stderr)
    req = urllib.request.Request(url, headers={'User-Agent': 'rdil-make-sysroot'})
    with urllib.request.urlopen(req, timeout=60) as r:
        data = r.read()
    if dest:
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        with open(dest + '.part', 'wb') as f:
            f.write(data)
        os.rename(dest + '.part', dest)
        return dest
    return data


# Bullseye's LTS ended in 2026: what the security archive held may have moved to
# archive.debian.org, so try that when the live mirror says 404.
FALLBACKS = ['https://archive.debian.org/debian-security', 'https://archive.debian.org/debian',
             'https://deb.debian.org/debian']


def get_deb(f, local):
    last = None
    for base in [f['_base']] + FALLBACKS:
        try:
            return fetch(f"{base}/{f['Filename']}", local)
        except urllib.error.HTTPError as e:
            last = e
    raise last


def version_key(v):
    # Good enough for choosing between the suites' versions of one package.
    def parts(s):
        return [int(x) if x.isdigit() else x for x in re.findall(r'\d+|[a-zA-Z]+|~', s)]
    return parts(v)


def vcmp(a, b):
    r = subprocess.run(['dpkg', '--compare-versions', a, 'gt', b])
    return r.returncode == 0


def load_index(debarch):
    pkgs = {}
    for base, suite, comp in MIRRORS:
        url = f'{base}/dists/{suite}/{comp}/binary-{debarch}/Packages.xz'
        local = os.path.join(CACHE, f'{suite}-{debarch}-Packages.xz')
        try:
            data = lzma.decompress(open(fetch(url, local), 'rb').read()).decode('utf-8', 'replace')
        except Exception as e:   # a suite with no such index: skip
            print('  (no index for', suite, e, ')', file=sys.stderr)
            continue
        for block in data.split('\n\n'):
            f = {}
            key = None
            for line in block.split('\n'):
                if line.startswith((' ', '\t')) and key:
                    f[key] += '\n' + line
                elif ':' in line:
                    key, _, val = line.partition(':')
                    f[key] = val.strip()
            n = f.get('Package')
            if not n:
                continue
            f['_base'] = base
            if n not in pkgs or vcmp(f['Version'], pkgs[n]['Version']):
                pkgs[n] = f
    return pkgs


def deps_of(f):
    out = []
    for field in ('Pre-Depends', 'Depends'):
        for dep in f.get(field, '').split(','):
            alts = [re.sub(r'\s*[(\[].*', '', a).strip().split(':')[0] for a in dep.split('|')]
            out.append([a for a in alts if a])
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('arch', choices=sorted(DEBARCH))
    ap.add_argument('--dest')
    ap.add_argument('--qemu', action='store_true')
    ap.add_argument('--runtime', action='store_true', help='also the run-time libraries (for qemu runs)')
    a = ap.parse_args()
    dest = a.dest or os.path.join(ROOT, f'sysroot-{a.arch}')
    debarch = DEBARCH[a.arch]
    print(f'sysroot {a.arch} (Debian 11 {debarch}) -> {dest}', file=sys.stderr)
    idx = load_index(debarch)
    provides = {}
    for n, f in idx.items():
        for p in f.get('Provides', '').split(','):
            p = re.sub(r'\s*[(\[].*', '', p).strip()
            if p:
                provides.setdefault(p, n)

    chosen, todo = {}, list(WANTED)
    while todo:
        n = todo.pop()
        n = n if n in idx else provides.get(n, n)
        if n in chosen or n not in idx:
            if n not in idx and n not in chosen:
                print('  warning: no package', n, file=sys.stderr)
            continue
        chosen[n] = idx[n]
        for alts in deps_of(idx[n]):
            for alt in alts:
                real = alt if alt in idx else provides.get(alt)
                if real and FOLLOW.match(real) and not SKIP.match(real):
                    todo.append(real)
                    break

    if a.runtime:
        todo = list(RUNTIME)
        while todo:
            n = todo.pop()
            n = n if n in idx else provides.get(n, n)
            if n in chosen or n not in idx or RUNTIME_SKIP.match(n):
                continue
            chosen[n] = idx[n]
            for alts in deps_of(idx[n]):
                for alt in alts:
                    real = alt if alt in idx else provides.get(alt)
                    if real:
                        todo.append(real)
                        break

    if os.path.isdir(dest):
        shutil.rmtree(dest)
    os.makedirs(dest)
    for n in sorted(chosen):
        f = chosen[n]
        local = os.path.join(CACHE, os.path.basename(f['Filename']))
        get_deb(f, local)
        h = hashlib.sha256(open(local, 'rb').read()).hexdigest()
        if h != f['SHA256']:
            os.remove(local)
            sys.exit(f'{n}: SHA-256 mismatch')
        subprocess.check_call(['dpkg', '-x', local, dest])
    with open(os.path.join(dest, 'PACKAGES'), 'w') as f:
        for n in sorted(chosen):
            f.write(f"{n} {chosen[n]['Version']}\n")

    # Absolute symlinks in a sysroot point at the host: make them relative.
    for dp, dn, fn in os.walk(dest):
        for name in dn + fn:
            p = os.path.join(dp, name)
            if os.path.islink(p):
                t = os.readlink(p)
                if t.startswith('/'):
                    new = os.path.join(dest, t.lstrip('/'))
                    os.unlink(p)
                    os.symlink(os.path.relpath(new, dp), p)
    print(f'{len(chosen)} packages unpacked', file=sys.stderr)

    if a.qemu:
        tools = os.path.join(ROOT, 'tools')
        os.makedirs(tools, exist_ok=True)
        host = load_index('amd64')
        f = host['qemu-user-static']
        local = os.path.join(CACHE, os.path.basename(f['Filename']))
        get_deb(f, local)
        tmp = os.path.join(tools, 'qemu-x')
        shutil.rmtree(tmp, ignore_errors=True)
        subprocess.check_call(['dpkg', '-x', local, tmp])
        for q in ('qemu-aarch64-static',):
            shutil.copy(os.path.join(tmp, 'usr', 'bin', q), os.path.join(tools, q))
        shutil.rmtree(tmp)
        print('qemu-aarch64-static ->', tools, file=sys.stderr)


main()
