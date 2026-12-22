"""Makes a runnable bundletool out of the jars Gradle has already downloaded, for a machine
without bundletool-all-<version>.jar.

  python tools/android/bundletool_shim.py [<out.jar>]      (target/bundletool-shim/shim.jar)

The jar holds a manifest only: its Class-Path names the jars in ~/.gradle. It is this
machine's; set BUNDLETOOL_JAR to it and run `build.ps1 -Aab`.
"""
import pathlib
import sys
import zipfile

CACHE = pathlib.Path.home() / '.gradle/caches/modules-2/files-2.1'
WANT = ['com.android.tools.build/bundletool', 'com.google.protobuf/protobuf-java', 'com.google.protobuf/protobuf-java-util',
        'com.google.guava/guava', 'com.google.guava/failureaccess', 'com.google.code.gson/gson',
        'com.google.auto.value/auto-value-annotations', 'org.bitbucket.b_c/jose4j', 'org.slf4j/slf4j-api',
        'com.google.dagger/dagger', 'javax.inject/javax.inject', 'com.android.tools.build/aapt2-proto',
        'com.google.errorprone/error_prone_annotations', 'com.android/zipflinger', 'com.android/signflinger',
        'com.android.tools.build/apksig', 'com.android.tools.ddms/ddmlib', 'com.android.tools/common', 'com.android.tools/annotations']


def version(p):
    return [int(x) if x.isdigit() else 0 for x in p.parent.parent.name.replace('-', '.').split('.')]


def main():
    root = pathlib.Path(__file__).resolve().parents[2]
    out = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else root / 'target/bundletool-shim/shim.jar'
    jars = []
    for w in WANT:
        found = [p for p in (CACHE / w).rglob('*.jar') if 'sources' not in p.name] if (CACHE / w).is_dir() else []
        if not found:
            print(f'not in the Gradle cache: {w}')
            continue
        jars.append(max(found, key=version))
    if not jars or 'bundletool' not in jars[0].name:
        sys.exit('no bundletool in the Gradle cache')
    line = 'Class-Path: ' + ' '.join(j.as_uri() for j in jars)
    lines = ['Manifest-Version: 1.0', 'Main-Class: com.android.tools.build.bundletool.BundleToolMain', line[:70]]
    lines += [' ' + line[i:i + 69] for i in range(70, len(line), 69)]
    out.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out, 'w') as z:
        z.writestr('META-INF/MANIFEST.MF', '\n'.join(lines) + '\n')
    print(f'{out}  ({jars[0].name})')


main()
