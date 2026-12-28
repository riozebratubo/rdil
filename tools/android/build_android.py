#!/usr/bin/env python3
"""Builds an rdil app's APK without Gradle on a Linux or macOS host: what build-android.ps1
and sdk.ps1 do on Windows (change them together). Called by build.sh.

    cargo -> llvm-strip -> aapt2 link -> lib/<abi>/libmain.so -> zipalign -> apksigner

The app's own build script (rdilc::build::app and android_app) has written what goes in
beside the code, under its OUT_DIR: dil_assets.txt (pictures and fonts) and dil_android/
(the version, the target SDK, the Java of the APK's own classes.dex, the manifest
fragments).
"""
import argparse
import glob
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import xml.etree.ElementTree as ET
import zipfile

# (run with -I, which leaves this script's folder out of the path)
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import cargo_steps  # noqa: E402  tools/cargo_steps.py

ANDNS = 'http://schemas.android.com/apk/res/android'
TOOLSNS = 'http://schemas.android.com/tools'
ET.register_namespace('android', ANDNS)
ET.register_namespace('tools', TOOLSNS)

TARGETS = {
    'arm64-v8a': ('aarch64-linux-android', 'aarch64-linux-android'),
    'armeabi-v7a': ('armv7-linux-androideabi', 'armv7a-linux-androideabi'),
    'x86_64': ('x86_64-linux-android', 'x86_64-linux-android'),
}


def die(message):
    sys.exit(f'build-android: {message}')


INSTALLER = './install-deps-macos.sh' if sys.platform == 'darwin' else './install-deps-linux.sh'
KEY_HELP = '''no signing key: %(file)s is missing.

Android builds sign the APK with a keystore that is kept out of the repository. Put this
file in place:

    %(file)s
        a Java keystore (JKS or PKCS12) holding one key:
        alias "androiddebugkey", store password "android", key password "android"

Use the copy you already sign with if you have one (apps installed with another key cannot
be updated by this build). To make a new one:

    keytool -genkeypair -keystore "%(file)s" -storepass android -keypass android -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Android Debug,O=Android,C=US"

or set RDIL_MAKE_DEBUG_KEY=1 and the build makes it. To sign with a release key instead, set
RDIL_KEYSTORE, RDIL_KEY_ALIAS, RDIL_STORE_PASS (and RDIL_KEY_PASS).'''


def run(args, what, **kw):
    if subprocess.run(args, **kw).returncode != 0:
        die(f'{what} failed')


def newest(directory):
    """The subfolder with the highest version for a name; stray ones are skipped."""
    found = []
    for path in glob.glob(os.path.join(directory, '*')):
        version = re.sub(r'[^0-9.].*$', '', os.path.basename(path))
        if os.path.isdir(path) and re.fullmatch(r'\d+(\.\d+)*\.?', version):
            found.append(([int(x) for x in version.split('.') if x], path))
    if not found:
        die(f'nothing installed under {directory}: run {INSTALLER}, which installs what is missing')
    return max(found)[1]


def find_javac():
    home = os.path.expanduser('~')
    candidates = []
    if os.environ.get('JAVA_HOME'):
        candidates.append(os.path.join(os.environ['JAVA_HOME'], 'bin', 'javac'))
    candidates.append(shutil.which('javac'))
    # Homebrew's, which it leaves off PATH and out of /usr/libexec/java_home (install-deps-macos.sh)
    candidates += [f'{prefix}/opt/openjdk@17/bin/javac' for prefix in ('/opt/homebrew', '/usr/local')]
    for pattern in (f'{home}/OpenJDK*/*/bin/javac', '/usr/lib/jvm/*/bin/javac',
                    f'{home}/.asdf/installs/java/*/bin/javac'):
        candidates += sorted(glob.glob(pattern), reverse=True)
    for c in candidates:
        # a version manager's shim can exist and still not run: ask it
        if c and os.access(c, os.X_OK) and subprocess.run([c, '-version'], capture_output=True).returncode == 0:
            return os.path.realpath(c)
    return None


class Tools:
    def __init__(self):
        home = os.path.expanduser('~')
        sdk = os.environ.get('ANDROID_SDK_ROOT') or os.environ.get('ANDROID_HOME')
        if not sdk:
            sdk = next((d for d in (f'{home}/Android/Sdk', f'{home}/Library/Android/sdk') if os.path.isdir(d)), None)
        if not sdk or not os.path.isdir(sdk):
            die(f'Android SDK not found. Set ANDROID_HOME, or run {INSTALLER} to install it.')
        ndk = os.environ.get('ANDROID_NDK_HOME') or os.environ.get('ANDROID_NDK_ROOT') or newest(os.path.join(sdk, 'ndk'))
        bt = newest(os.path.join(sdk, 'build-tools'))
        host = 'darwin-x86_64' if sys.platform == 'darwin' else 'linux-x86_64'
        llvm = os.path.join(ndk, 'toolchains/llvm/prebuilt', host, 'bin')
        platforms = [(int(m.group(1)), p) for p in glob.glob(os.path.join(sdk, 'platforms/android-*'))
                     if (m := re.fullmatch(r'android-(\d+)', os.path.basename(p)))]
        if not platforms:
            die(f'no numbered android-<n> platform under {sdk}/platforms: run {INSTALLER}, which installs one')
        self.sdk, self.ndk, self.build_tools = sdk, ndk, bt
        self.level, platform = max(platforms)
        self.android_jar = os.path.join(platform, 'android.jar')
        self.clang, self.clangxx = os.path.join(llvm, 'clang'), os.path.join(llvm, 'clang++')
        self.ar, self.strip = os.path.join(llvm, 'llvm-ar'), os.path.join(llvm, 'llvm-strip')
        self.aapt2, self.zipalign = os.path.join(bt, 'aapt2'), os.path.join(bt, 'zipalign')
        self.apksigner, self.d8 = os.path.join(bt, 'apksigner'), os.path.join(bt, 'd8')
        self.adb = os.path.join(sdk, 'platform-tools/adb')
        for tool in (self.clang, self.ar, self.strip, self.aapt2, self.zipalign, self.apksigner, self.d8, self.android_jar):
            if not os.path.exists(tool):
                die(f'missing tool: {tool} (run {INSTALLER} to install what is missing)')
        self.javac = find_javac()
        if self.javac:
            # apksigner, d8 and keytool run `java` from PATH
            os.environ['JAVA_HOME'] = os.path.dirname(os.path.dirname(self.javac))
            os.environ['PATH'] = os.path.dirname(self.javac) + os.pathsep + os.environ['PATH']


def cargo_env(tools, abi, min_sdk, release):
    """The NDK's clang as the linker and, for crates with C in them, the compiler; and
    where the Java tools are, for rdil-host-android's build script."""
    rust, clang = TARGETS[abi]
    clang += str(min_sdk)
    under = rust.replace('-', '_')
    env = dict(os.environ)
    env.update({
        f'CARGO_TARGET_{under.upper()}_LINKER': tools.clang,
        f'CC_{under}': tools.clang, f'CXX_{under}': tools.clangxx, f'AR_{under}': tools.ar,
        f'CFLAGS_{under}': f'--target={clang}', f'CXXFLAGS_{under}': f'--target={clang}',
        'RDIL_JAVAC': tools.javac or '', 'RDIL_D8': tools.d8 if tools.javac else '',
        'RDIL_ANDROID_JAR': tools.android_jar if tools.javac else '',
    })
    # 16 KB pages (Android 15 devices load nothing aligned to less), and the build id LLDB,
    # ndk-stack and Play pair the symbols by
    flags = f'-Clink-arg=--target={clang} -Clink-arg=-Wl,-z,max-page-size=16384 -Clink-arg=-Wl,--build-id=sha1'
    if release:
        # the standard library built again, small (DECISIONS D5), and the linker's share
        flags += (' -Zunstable-options -Cpanic=immediate-abort -Zlocation-detail=none -Zfmt-debug=none'
                  ' -Cforce-unwind-tables=no -Clink-arg=-Wl,--icf=all -Clink-arg=-Wl,--hash-style=gnu')
        if min_sdk >= 23:
            flags += ' -Clink-arg=-Wl,--pack-dyn-relocs=android'
    if os.environ.get('RDIL_RUSTFLAGS'):
        flags += ' ' + os.environ['RDIL_RUSTFLAGS']
    env['RUSTFLAGS'] = flags
    return rust, env


# What cargo says of the config's patches when -Zbuild-std resolves the standard library's own
# workspace with them (tools/rdil-install/use.ps1's Test-RdilPatchNoise).
PATCH_NOISE = re.compile(r'was not used in the crate graph$|^help: Check that the patched package version|'
                         r'^\s+(with the dependency requirements\. If the patch|what is locked in the Cargo\.lock file, run|'
                         r'version\. This may also occur with an optional)')


def build_lane(tools, o, abi):
    """An app's cdylib for one ABI: (the unstripped library, the build script's OUT_DIR)."""
    rust, env = cargo_env(tools, abi, o.min_sdk, not o.debug)
    target_dir = os.environ.get('RDIL_TARGET_DIR') or os.path.join(o.root, 'target/android')
    cargo = ['cargo', 'build', '-p', o.package, '--example', o.target, '--target', rust,
             '--target-dir', target_dir, '--message-format', 'json-render-diagnostics']
    if not o.debug:
        cargo += ['--profile', 'release-sym', '-Zbuild-std=std,panic_abort', '-Zbuild-std-features=optimize_for_size']
    cargo += ['--features', ','.join(['android'] + [f for f in o.features.split(',') if f])]
    # an app outside this repository's workspace: its manifest, and the config patching rdil's crates to the
    # tree its Manifest.json picks (build.sh through tools/rdil-install, DECISIONS D76)
    outside = []
    if os.environ.get('RDIL_APP_MANIFEST'):
        outside += ['--manifest-path', os.environ['RDIL_APP_MANIFEST']]
    if os.environ.get('RDIL_CARGO_CONFIG'):
        outside += ['--config', os.environ['RDIL_CARGO_CONFIG']]
    cargo += outside
    if o.clean:
        subprocess.run(['cargo', 'clean', '-p', o.package, '--target-dir', target_dir, '--target', rust] + outside, cwd=o.root, capture_output=True)
    # RDIL_STEPS=1 (buildall): a "[n/N]" line per unit, tools/cargo_steps.py
    steps = cargo_steps.Steps(cargo_steps.count(cargo[1:], cwd=o.root, env=env))
    done = subprocess.Popen(cargo, cwd=o.root, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    # the JSON read on a thread while what cargo says is shown, less what -Zbuild-std says of
    # the config's patches (none of them is the standard library's)
    got = []

    def read_json():
        lines = []
        for line in done.stdout:
            lines.append(line)
            steps.line(line)
        got.append(''.join(lines))

    reader = threading.Thread(target=read_json)
    reader.start()
    for line in done.stderr:
        if not (outside and PATCH_NOISE.search(line)):
            sys.stderr.write(line)
    reader.join()
    done.wait()
    out_text = got[0] if got else ''
    if done.returncode != 0:
        die(f'cargo build -p {o.package} failed ({abi})')
    library = out_dir = None
    mine = re.compile(r'[/\\#]' + re.escape(o.package) + r'(#|@|$)')
    for line in out_text.splitlines():
        if not line.startswith('{'):
            continue
        m = json.loads(line)
        if not mine.search(m.get('package_id', '')):
            continue
        if m['reason'] == 'build-script-executed':
            out_dir = m['out_dir']
        elif m['reason'] == 'compiler-artifact' and m['target']['name'] == o.target and 'example' in m['target']['kind']:
            library = next((f for f in m['filenames'] if f.endswith('.so')), m['filenames'][0])
    if not library or not out_dir:
        die(f'cargo built no library for {o.package}\'s example "{o.target}"')
    return library, out_dir


def lines(path):
    if not os.path.exists(path):
        return []
    with open(path, encoding='utf-8-sig') as f:
        return [line for line in f.read().splitlines() if line.strip()]


def local(tag):
    return tag.rsplit('}', 1)[-1]


def key(e):
    return f'{local(e.tag)}|{e.get("{%s}name" % ANDNS, "")}'


def merge_manifest(base, fragments, package, has_code, out):
    """What the app's features need in the manifest, merged into a copy of it. An element
    already there has its children merged."""
    tree = ET.parse(base)
    man = tree.getroot()
    app = man.find('application')
    if app is None:
        die(f'{base} has no <application>')
    have = {key(e): e for e in list(man) + list(app)}

    def clean(e):
        # tools: attributes are Gradle's merge instructions; ${applicationId} is the package
        for a in list(e.attrib):
            if a.startswith('{%s}' % TOOLSNS):
                del e.attrib[a]
            elif '${applicationId}' in e.attrib[a]:
                e.attrib[a] = e.attrib[a].replace('${applicationId}', package)
        for child in e:
            clean(child)

    def copy(e):
        n = ET.fromstring(ET.tostring(e))
        clean(n)
        return n

    def inner(e):
        return b''.join(ET.tostring(c).strip() for c in e)

    def merge_children(src, into):
        # an intent-filter has no name: compared whole
        def child_key(c):
            return b'intent-filter|' + inner(c) if local(c.tag) == 'intent-filter' else key(c)

        there = {child_key(c) for c in into}
        for c in src:
            if child_key(c) not in there:
                there.add(child_key(c))
                into.append(copy(c))

    def add_all(src, to):
        for e in src:
            if e.get('{%s}node' % TOOLSNS) == 'remove':
                continue
            k = key(e)
            if k in have:
                merge_children(e, have[k])
            else:
                have[k] = copy(e)
                to.append(have[k])

    for f in fragments:
        root = ET.parse(f).getroot()
        if local(root.tag) == 'manifest':
            # a library's own AndroidManifest.xml (PUSH: Firebase's AARs): its entries beside
            # the app's, the application's into the app's
            add_all([e for e in root if local(e.tag) not in ('application', 'uses-sdk')], man)
            lib_app = root.find('application')
            if lib_app is not None:
                add_all(lib_app, app)
            continue
        if local(root.tag) != 'dil-manifest-additions':
            die(f'{f}: not a manifest fragment')
        for tag, into in (('manifest', man), ('application', app)):
            section = root.find(tag)
            if section is not None:
                add_all(section, into)
    # <application> after the permissions it uses, as aapt2 wants
    man.remove(app)
    man.append(app)
    if has_code:
        app.set('{%s}hasCode' % ANDNS, 'true')
    tree.write(out, encoding='utf-8', xml_declaration=True)


def add(z, path, name, stored=False):
    z.write(path, name, compress_type=zipfile.ZIP_STORED if stored else zipfile.ZIP_DEFLATED)


def dex_name(i, prefix=''):
    return f'{prefix}classes{"" if i == 0 else i + 1}.dex'


def pick_device(tools, serial):
    """(adb, serial): the device asked for, else the one attached."""
    adb = tools.adb if os.path.exists(tools.adb) else shutil.which('adb')
    if not adb:
        die(f'adb not found (run {INSTALLER})')
    serial = serial or os.environ.get('ANDROID_SERIAL')
    if not serial:
        listed = subprocess.run([adb, 'devices'], capture_output=True, text=True).stdout.splitlines()[1:]
        attached = [line.split()[0] for line in listed if line.strip().endswith('device')]
        if len(attached) != 1:
            die('no device or emulator attached' if not attached else f'more than one device attached ({", ".join(attached)}): pass --serial')
        serial = attached[0]
    return adb, serial


def preflight(o, tools):
    """What signing, --aab and --install need, before anything is compiled; pick_device's answer
    with --install. A missing debug key stops the build: one made anew would sign with another key
    than the apps on your phone were installed with, and Android refuses such an update."""
    key = os.path.join(o.root, 'keys/debug.keystore')
    if os.environ.get('RDIL_KEYSTORE'):
        if not os.path.exists(os.environ['RDIL_KEYSTORE']):
            die(f'RDIL_KEYSTORE names no file: {os.environ["RDIL_KEYSTORE"]}')
        if not os.environ.get('RDIL_KEY_ALIAS') or not os.environ.get('RDIL_STORE_PASS'):
            die('RDIL_KEYSTORE needs RDIL_KEY_ALIAS and RDIL_STORE_PASS (and RDIL_KEY_PASS when it differs)')
    elif not os.path.exists(key) and os.environ.get('RDIL_MAKE_DEBUG_KEY') != '1':
        die(KEY_HELP % {'file': key})
    if o.aab:
        bundletool = os.environ.get('BUNDLETOOL_JAR')
        if not bundletool or not os.path.exists(bundletool):
            die('--aab needs bundletool: download bundletool-all-<version>.jar from '
                'https://github.com/google/bundletool/releases and set BUNDLETOOL_JAR to its path.')
        if not tools.javac:
            die('--aab needs a JDK (java and jarsigner): set JAVA_HOME')
    return pick_device(tools, o.serial) if o.install else (None, None)


ABI_RULE = f'abis is a list of one or more of {", ".join(sorted(TARGETS))}, each once; the first is the main lane'


def android_manifest(project, variant):
    """AndroidManifest[.<variant>].json, Android's optional platform manifest: (the app's name
    from Manifest.json with its keys over it, its "abis"). rdilc's build script checks the
    file's other keys (rdilc::build_android)."""
    merged, abis = {}, []
    leaf = f'AndroidManifest.{variant}.json' if variant else 'AndroidManifest.json'
    if variant and not os.path.exists(os.path.join(project, leaf)):
        leaf = 'AndroidManifest.json'
    for name in ('Manifest.json', leaf):
        path = os.path.join(project, name)
        if not os.path.exists(path):
            continue
        try:
            with open(path, encoding='utf-8-sig') as f:
                own = json.load(f)
        except ValueError as e:
            die(f'{name}: not JSON ({e})')
        if not isinstance(own, dict):
            die(f'{name}: not a JSON object')
        merged.update(own)
        if name == leaf and 'abis' in own:
            abis = own['abis']
            if (not isinstance(abis, list) or not abis or any(a not in TARGETS for a in map(str, abis))
                    or any(not isinstance(a, str) for a in abis) or len(set(abis)) != len(abis)):
                die(f'{leaf}: {ABI_RULE}')
    name = merged.get('name')
    return (name if isinstance(name, str) else ''), abis, leaf


def build(o):
    root = o.root
    tools = Tools()
    adb, serial = preflight(o, tools)
    newest_sdk = tools.level
    target_sdk, android_jar = newest_sdk, tools.android_jar

    def pin(level, source):
        # aapt2 links against that platform's jar when installed, else the newest, which
        # still knows every attribute the pinned level does
        nonlocal target_sdk, android_jar
        if level < o.min_sdk:
            die(f'{source} asks for target SDK {level}, below minSdk {o.min_sdk}')
        if level > newest_sdk:
            die(f'{source} asks for target SDK {level}; the newest platform installed is android-{newest_sdk}')
        target_sdk = level
        jar = os.path.join(tools.sdk, f'platforms/android-{level}/android.jar')
        if os.path.exists(jar):
            android_jar = jar

    if o.target_sdk > 0:
        pin(o.target_sdk, '--target-sdk')
    print(f'SDK         {tools.sdk}')
    print(f'NDK         {os.path.basename(tools.ndk)}')
    print(f'build-tools {os.path.basename(tools.build_tools)}')
    # the lanes: --abi's, else AndroidManifest.json's "abis", else arm64-v8a; --armv7 adds
    # armeabi-v7a to any of them. The first is the main lane: the assets and the dex are its.
    central_name, manifest_abis, android_leaf = android_manifest(o.project, o.variant)
    abis = [o.abi or 'arm64-v8a']
    if manifest_abis:
        if o.abi:
            print(f"note: --abi {o.abi} replaces {android_leaf}'s abis ({' '.join(manifest_abis)})")
        else:
            abis = list(manifest_abis)
    if o.armv7 and 'armeabi-v7a' not in abis:
        abis.append('armeabi-v7a')
    o.abi = abis[0]
    print(f'platform    android-{target_sdk}   abi {" ".join(abis)}   minSdk {o.min_sdk}')
    print('ime bridge  ' + (f'javac {tools.javac}' if tools.javac else 'off: no JDK found (set JAVA_HOME)'))
    print()

    # ---- the app: its name, its manifest ----
    leaf = f'AndroidManifest.{o.variant}.xml' if o.variant else 'AndroidManifest.xml'
    fallback = bool(o.variant) and not os.path.exists(os.path.join(o.project, leaf))
    if fallback:
        leaf = 'AndroidManifest.xml'
    manifest = os.path.join(o.project, leaf)
    if not os.path.exists(manifest):
        die(f'{o.project} has no {leaf}')
    # (named after the app's folder, as DIL's builds)
    base = os.path.basename(os.path.normpath(o.project))
    if base == 'app':   # <name>/app, an app beside its core: named <name>
        base = os.path.basename(os.path.dirname(os.path.normpath(o.project))) or base
    app_full = f'{base}-{o.variant}' if o.variant else base
    tree = ET.parse(manifest)
    man = tree.getroot()
    package = man.get('package')
    if not package:
        die(f'{manifest} declares no package')
    app_element = man.find('application')
    label = app_element.get('{%s}label' % ANDNS, '')
    changed = False
    # (android:label, else the name of Manifest.json with AndroidManifest.json's keys over it)
    if not label and central_name:
        label = central_name
        if label:
            # aapt2 takes a value starting with @ or ? as a reference: a name is text
            app_element.set('{%s}label' % ANDNS, '\\' + label if label[0] in '@?' else label)
            changed = True
    label = label or app_full
    rename = []
    if fallback:
        segment = re.sub(r'[^A-Za-z0-9_]', '_', o.variant)
        if segment[:1].isdigit():
            segment = 'v' + segment
        package = f'{package}.{segment}'
        rename = ['--rename-manifest-package', package]
        if not label.startswith('@'):
            label = f'{label} ({o.variant})'
            app_element.set('{%s}label' % ANDNS, label)
            changed = True

    suffix = '-debug' if o.debug else ''
    work = os.path.join(root, f'target/apk/{o.abi}-{app_full}{suffix}')
    out = os.path.abspath(os.path.join(root, o.out_dir or 'out'))
    if o.clean:
        shutil.rmtree(work, ignore_errors=True)
    os.makedirs(work, exist_ok=True)
    os.makedirs(out, exist_ok=True)
    print(f'app         {app_full}   {package}   "{label}"')
    if o.debug:
        print('mode        debug (dev profile, debuggable)')
    print(f'project     {o.project}\n', flush=True)
    if changed:
        manifest = os.path.join(work, 'AndroidManifest.variant.xml')
        tree.write(manifest, encoding='utf-8', xml_declaration=True)

    # ---- 1. compile and strip, a lane an ABI (the rest comes from the first) ----
    lanes = []
    for abi in abis:
        library, out_dir = build_lane(tools, o, abi)
        d = os.path.join(work, abi)
        os.makedirs(d, exist_ok=True)
        # (the next app's build writes the same libmain.so: kept symbolised for ndk-stack)
        so, stripped = os.path.join(d, 'libmain.so'), os.path.join(d, 'libmain.stripped.so')
        shutil.copyfile(library, so)
        run([tools.strip, '--strip-all', '-o', stripped, so], f'strip ({abi})')
        # the prebuilt shared libraries a crate asked to ship beside it (rdil-pdfium's
        # libpdfium.so: DIL's gen/dil_shared_libs.txt), from rdil_shared_libs/ by the library
        # (in the profile folder: the library's own, or its parent's for an example's)
        extra = []
        for up in (os.path.dirname(library), os.path.dirname(os.path.dirname(library))):
            shared = os.path.join(up, 'rdil_shared_libs')
            if os.path.isdir(shared):
                extra = sorted(os.path.join(shared, f) for f in os.listdir(shared) if f.endswith('.so'))
                break
        # only what this library needs: the folder is shared by every app built here
        if extra:
            with open(library, 'rb') as f:
                needs = f.read()
            extra = [x for x in extra if os.path.basename(x).encode() + b'\0' in needs]
        lanes.append({'abi': abi, 'so': stripped, 'unstripped': so, 'out_dir': out_dir, 'extra': extra})
    gen = os.path.join(lanes[0]['out_dir'], 'dil_android')

    # ---- 2. the APK's own classes.dex ----
    app_dex = []
    java = lines(os.path.join(gen, 'java.txt'))
    if java:
        if not tools.javac:
            print('warning: the app asks for Java in its APK, but no JDK was found (set JAVA_HOME): '
                  'what its manifest names will not resolve', file=sys.stderr)
        else:
            classes, dex = os.path.join(work, 'classes'), os.path.join(work, 'dex')
            for d in (classes, dex):
                shutil.rmtree(d, ignore_errors=True)
                os.makedirs(d)
            # libraries the app's Java is written against and packs (PUSH: Firebase's jars)
            jars = lines(os.path.join(gen, 'jars.txt'))
            cp = ['-classpath', os.pathsep.join(jars)] if jars else []
            run([tools.javac, '-source', '8', '-target', '8', '-Xlint:-options', '-nowarn', '-encoding', 'UTF-8',
                 '-bootclasspath', android_jar] + cp + ['-d', classes] + java, "javac (the APK's classes)")
            found = sorted(glob.glob(os.path.join(classes, '**/*.class'), recursive=True))
            args = os.path.join(work, 'd8-args.txt')
            with open(args, 'w') as f:
                f.write('\n'.join(['--release', '--min-api', str(o.min_sdk), '--lib', android_jar, '--output', dex] + found + jars))
            run([tools.d8, '@' + args], "d8 (the APK's classes)")
            app_dex = sorted(glob.glob(os.path.join(dex, 'classes*.dex')),
                             key=lambda p: int(re.sub(r'\D', '', os.path.basename(p)) or 1))

    # ---- 3. resources + manifest -> base APK ----
    if o.debug:
        # run-as, and lldb-server running as the app's user, need a debuggable app
        t = ET.parse(manifest)
        t.getroot().find('application').set('{%s}debuggable' % ANDNS, 'true')
        manifest = os.path.join(work, 'AndroidManifest.debug.xml')
        t.write(manifest, encoding='utf-8', xml_declaration=True)
    link_manifest = manifest
    fragments = lines(os.path.join(gen, 'manifest_additions.txt'))
    if fragments:
        link_manifest = os.path.join(work, 'AndroidManifest.merged.xml')
        merge_manifest(manifest, fragments, package, bool(app_dex), link_manifest)
        print(f'manifest    merged with {len(fragments)} fragment(s)')
    sdk_line = lines(os.path.join(gen, 'target_sdk.txt'))
    if o.target_sdk <= 0 and sdk_line:
        pin(int(sdk_line[0].strip()), '[package.metadata.rdil] target_sdk')
    pinned = '' if target_sdk == newest_sdk else f'   (pinned; newest installed android-{newest_sdk})'
    print(f'targetSdk   {target_sdk}{pinned}   jar {android_jar}')
    # the version wins over any in the manifest
    version, version_name, version_code = [], None, None
    v = lines(os.path.join(gen, 'version.txt'))
    if v:
        version_name, version_code = v[0].split('\t', 1)
        version = ['--version-name', version_name, '--version-code', version_code]
        print(f'version     {version_name} ({version_code})')
    # the app's own res/ (the launcher icon), compiled first; a variant may name a res.<variant>/
    res_dir = os.path.join(o.project, 'res')
    if o.variant and os.path.isdir(os.path.join(o.project, f'res.{o.variant}')):
        res_dir = os.path.join(o.project, f'res.{o.variant}')
    res = []
    if os.path.isdir(res_dir):
        compiled = os.path.join(work, 'compiled-res.zip')
        run([tools.aapt2, 'compile', '--dir', res_dir, '-o', compiled], 'aapt2 compile (resources)')
        res = ['-R', compiled]
        print(f'resources   {res_dir}')
    raw, aligned = os.path.join(work, 'raw.apk'), os.path.join(work, 'aligned.apk')
    apk = os.path.join(out, f'{app_full}{suffix}.apk')
    for f in (raw, aligned, apk):
        if os.path.exists(f):
            os.remove(f)
    # library resources (PUSH: Firebase's AARs), "<package>TAB<res dir>" a line: compiled,
    # linked as overlays under the app's, and their R classes generated and dexed
    aar_res = lines(os.path.join(gen, 'aar_res.txt'))
    r_java = os.path.join(work, 'r-java')
    if aar_res:
        lib_compiled = os.path.join(work, 'compiled-lib-res')
        os.makedirs(lib_compiled, exist_ok=True)
        pkgs = []
        for i, line in enumerate(aar_res):
            pkg, rdir = line.split('\t', 1)
            flat = os.path.join(lib_compiled, f'lib{i:03}.zip')
            run([tools.aapt2, 'compile', '--dir', rdir, '-o', flat], f'aapt2 compile ({rdir})')
            res += ['-R', flat]
            if pkg not in pkgs:
                pkgs.append(pkg)
        shutil.rmtree(r_java, ignore_errors=True)
        os.makedirs(r_java)
        res += ['--auto-add-overlay', '--java', r_java, '--extra-packages', ':'.join(pkgs)]
        print(f'resources   {len(aar_res)} librar{"y" if len(aar_res) == 1 else "ies"} (AAR)')
    link = ['-I', android_jar, '--manifest', link_manifest, '--min-sdk-version', str(o.min_sdk),
            '--target-sdk-version', str(target_sdk)] + version + rename + res
    sys.stdout.flush()
    run([tools.aapt2, 'link', '-o', raw] + link, 'aapt2 link')
    # the R classes the link wrote, dexed as one more classes<N>.dex after the app's
    if aar_res:
        if not tools.javac:
            die("PUSH needs a JDK for the libraries' R classes (set JAVA_HOME)")
        r_classes, r_dex = os.path.join(work, 'r-classes'), os.path.join(work, 'r-dex')
        for d in (r_classes, r_dex):
            shutil.rmtree(d, ignore_errors=True)
            os.makedirs(d)
        r_sources = glob.glob(os.path.join(r_java, '**', 'R.java'), recursive=True)
        run([tools.javac, '-source', '8', '-target', '8', '-Xlint:-options', '-nowarn', '-encoding', 'UTF-8', '-d', r_classes] + r_sources, 'javac (R classes)')
        found = glob.glob(os.path.join(r_classes, '**', '*.class'), recursive=True)
        args = os.path.join(work, 'r-d8-args.txt')
        with open(args, 'w') as f:
            f.write('\n'.join(['--release', '--min-api', str(o.min_sdk), '--lib', android_jar, '--output', r_dex] + found))
        run([tools.d8, '@' + args], 'd8 (R classes)')
        app_dex += sorted(glob.glob(os.path.join(r_dex, 'classes*.dex')))

    # ---- 4. the library, the pictures and fonts, the dex ----
    # (libmain.so deflated: extractNativeLibs=true, so the smallest APK wins)
    assets = {}
    for line in lines(os.path.join(lanes[0]['out_dir'], 'dil_assets.txt')):
        path, file = line.split('\t', 1)
        if not os.path.exists(file):
            die(f'there is no file at {file} (asset {path})')
        assets[path] = file
    with zipfile.ZipFile(raw, 'a') as z:
        for lane in lanes:
            add(z, lane['so'], f'lib/{lane["abi"]}/libmain.so')
            for x in lane['extra']:
                add(z, x, f'lib/{lane["abi"]}/{os.path.basename(x)}')
        for path, file in assets.items():
            # a font is stored, not deflated: rdil reads it straight out of the mapped APK
            add(z, file, f'assets/{path}', stored=bool(re.search(r'\.(ttf|otf|ttc)$', path)))
        for i, d in enumerate(app_dex):
            add(z, d, dex_name(i))
    if assets:
        print(f'packed {len(assets)} asset(s) into assets/')
    if app_dex:
        print(f'packed {len(app_dex)} dex file(s): {sum(map(os.path.getsize, app_dex)):,} bytes')

    # ---- 5. align, then sign (apksigner preserves alignment) ----
    run([tools.zipalign, '-f', '4', raw, aligned], 'zipalign')
    ks, alias, ks_pass, key_pass = os.path.join(root, 'keys/debug.keystore'), 'androiddebugkey', 'android', 'android'
    if os.environ.get('RDIL_KEYSTORE'):
        # (checked before the build, as --aab's and --install's needs: preflight)
        ks, alias, ks_pass = os.environ['RDIL_KEYSTORE'], os.environ['RDIL_KEY_ALIAS'], os.environ['RDIL_STORE_PASS']
        key_pass = os.environ.get('RDIL_KEY_PASS') or ks_pass
    if not os.path.exists(ks):
        keytool = os.path.join(os.path.dirname(tools.javac), 'keytool') if tools.javac else shutil.which('keytool')
        if not keytool:
            die('keytool not found: set JAVA_HOME, or put a keystore at keys/debug.keystore')
        print('generating keys/debug.keystore')
        os.makedirs(os.path.dirname(ks), exist_ok=True)
        run([keytool, '-genkeypair', '-keystore', ks, '-storepass', 'android', '-keypass', 'android', '-alias', 'androiddebugkey',
             '-keyalg', 'RSA', '-keysize', '2048', '-validity', '10000', '-dname', 'CN=Android Debug,O=Android,C=US'], 'keytool')
    # the passwords go through the environment, never a command line
    os.environ['RDIL_SIGN_KS_PASS_'], os.environ['RDIL_SIGN_KEY_PASS_'] = ks_pass, key_pass
    # v1 (JAR) signing off: it would add META-INF entries, and minSdk 24 verifies v2
    run([tools.apksigner, 'sign', '--ks', ks, '--ks-key-alias', alias, '--ks-pass', 'env:RDIL_SIGN_KS_PASS_',
         '--key-pass', 'env:RDIL_SIGN_KEY_PASS_', '--min-sdk-version', str(o.min_sdk), '--v1-signing-enabled', 'false',
         '--v2-signing-enabled', 'true', '--v3-signing-enabled', 'false', '--out', apk, aligned], 'apksigner')
    print()
    for lane in lanes:
        print(f'{"libmain.so (" + lane["abi"] + ")":<28} {os.path.getsize(lane["so"]):>10,} bytes')
    print(f'{"APK":<28} {os.path.getsize(apk):>10,} bytes')
    print(f'\n-> {apk}')
    if o.debug:
        # the unstripped libraries LLDB reads (paired by build id), and where the sources are
        symbols = os.path.join(out, f'{app_full}-debug-symbols')
        shutil.rmtree(symbols, ignore_errors=True)
        for lane in lanes:
            os.makedirs(os.path.join(symbols, lane['abi']))
            shutil.copyfile(lane['unstripped'], os.path.join(symbols, lane['abi'], 'libmain.so'))
        with open(os.path.join(symbols, 'debug-target.json'), 'w', encoding='utf-8') as f:
            json.dump({'package': package, 'project': o.project, 'abi': o.abi, 'apk': apk}, f)
        print(f'-> {symbols}')

    # ---- 6. --aab: the App Bundle Play takes, and the native debug symbols ----
    if o.aab:
        bundletool = os.environ['BUNDLETOOL_JAR']
        with open(link_manifest, encoding='utf-8') as f:
            if not version_code and 'versionCode' not in f.read():
                die("--aab needs a version: version_name and version_code in Cargo.toml's [package.metadata.rdil]")
        jdk = os.path.dirname(tools.javac)
        proto, base = os.path.join(work, 'proto.apk'), os.path.join(work, 'base.zip')
        run([tools.aapt2, 'link', '--proto-format', '-o', proto] + link, 'aapt2 link --proto-format')
        # the APK's content in other places: the manifest in manifest/, the classes in dex/
        with zipfile.ZipFile(proto) as src, zipfile.ZipFile(base, 'w', zipfile.ZIP_DEFLATED) as dst:
            for e in src.infolist():
                name = 'manifest/AndroidManifest.xml' if e.filename == 'AndroidManifest.xml' else e.filename
                dst.writestr(name, src.read(e), compress_type=zipfile.ZIP_DEFLATED)
            for lane in lanes:
                add(dst, lane['so'], f'lib/{lane["abi"]}/libmain.so')
                for x in lane['extra']:
                    add(dst, x, f'lib/{lane["abi"]}/{os.path.basename(x)}')
            for path, file in assets.items():
                add(dst, file, f'assets/{path}')
            for i, d in enumerate(app_dex):
                add(dst, d, dex_name(i, 'dex/'))
        aab = os.path.join(out, f'{app_full}.aab')
        config = os.path.join(root, 'tools/android/BundleConfig.json')
        run([os.path.join(jdk, 'java'), '-jar', bundletool, 'build-bundle', f'--modules={base}', f'--output={aab}',
             f'--config={config}', '--overwrite'], 'bundletool build-bundle')
        run([os.path.join(jdk, 'jarsigner'), '-keystore', ks, '-storepass:env', 'RDIL_SIGN_KS_PASS_', '-keypass:env',
             'RDIL_SIGN_KEY_PASS_', '-sigalg', 'SHA256withRSA', '-digestalg', 'SHA-256', aab, alias], 'jarsigner',
            stdout=subprocess.DEVNULL)
        symbols = os.path.join(out, f'{app_full}-native-debug-symbols.zip')
        with zipfile.ZipFile(symbols, 'w', zipfile.ZIP_DEFLATED) as z:
            for lane in lanes:
                add(z, lane['unstripped'], f'{lane["abi"]}/libmain.so')
        print(f'{"AAB":<28} {os.path.getsize(aab):>10,} bytes')
        print(f'-> {aab}')

    # ---- 7. --install ----
    if o.install:
        dev = [adb, '-s', serial]
        print(f'\ninstalling to {serial}', flush=True)
        run(dev + ['install', '-r', apk], 'adb install')
        if version_name:
            # the installed package must report the version this build was given
            dump = subprocess.run(dev + ['shell', 'dumpsys', 'package', package], capture_output=True, text=True).stdout
            got_name = (re.search(r'versionName=(\S+)', dump) or [None, ''])[1]
            got_code = (re.search(r'versionCode=(\d+)', dump) or [None, ''])[1]
            if (got_name, got_code) != (version_name, version_code):
                die(f'installed {package} reports versionName={got_name} versionCode={got_code}, expected {version_name} ({version_code})')
            print(f'verified    dumpsys package: versionName={got_name} versionCode={got_code}')
        # the manifest's launcher activity
        activities = man.find('application').findall('activity')

        def is_launcher(a):
            return any(c.get('{%s}name' % ANDNS) == 'android.intent.category.LAUNCHER' for c in a.iter('category'))

        chosen = next((a for a in activities if is_launcher(a)), activities[0] if activities else None)
        activity = (chosen.get('{%s}name' % ANDNS) if chosen is not None else None) or 'android.app.NativeActivity'
        run(dev + ['shell', 'am', 'start', '-n', f'{package}/{activity}'], 'adb am start')


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument('--project', required=True)
    p.add_argument('--package', required=True, help="the cargo package (not the manifest's)")
    p.add_argument('--abi', default='', choices=sorted(TARGETS),
                   help='default: the app\'s AndroidManifest.json "abis", else arm64-v8a')
    p.add_argument('--min-sdk', type=int, default=24)
    p.add_argument('--target-sdk', type=int, default=0)
    p.add_argument('--target', default='main', help='the example (cdylib) target to build')
    p.add_argument('--variant', default='')
    p.add_argument('--out-dir', default='')
    p.add_argument('--features', default='')
    p.add_argument('--serial', default='')
    for flag in ('clean', 'install', 'aab', 'armv7', 'debug'):
        p.add_argument('--' + flag, action='store_true')
    o = p.parse_args()
    o.root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    o.project = os.path.abspath(o.project)
    cargo_bin = os.path.expanduser('~/.cargo/bin')
    if os.path.isdir(cargo_bin):
        os.environ['PATH'] = cargo_bin + os.pathsep + os.environ['PATH']
    build(o)


if __name__ == '__main__':
    main()
