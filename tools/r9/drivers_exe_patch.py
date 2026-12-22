# R9: DIL's Windows drivers (tools/windows/*-test.ps1, uia-smoke.ps1) take -ExePath, an exe
# anywhere, so rdil's suite (tools/windows/windows-suite.ps1) drives rdil's builds
# with the same checks. Without -Exe they find DIL's out\<App>-win64 as before.
import re
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'
tools = f'{root}/tools/windows'
old_find = '''$exe  = Get-ChildItem (Join-Path $root "out\\$App-win64") -Filter '*.exe' | Select-Object -First 1
if (-not $exe) { throw "build $App for Windows first" }'''
new_find = '''$exe  = if ($ExePath) { Get-Item $ExePath } else { Get-ChildItem (Join-Path $root "out\\$App-win64") -Filter '*.exe' | Select-Object -First 1 }
if (-not $exe) { throw "build $App for Windows first" }'''
for name in ['geometry-test', 'input-test', 'theme-test', 'uia-smoke']:
    p = f'{tools}/{name}.ps1'
    s = open(p, encoding='utf-8').read()
    if '$ExePath' in s:
        continue
    assert s.count(old_find) == 1, name
    s = s.replace(old_find, new_find)
    if "param([string] $App = 'blank')" in s:
        s = s.replace("param([string] $App = 'blank')", "param([string] $App = 'blank', [string] $ExePath = '')")
    else:
        s = s.replace("    [string] $App = 'blank',", "    [string] $App = 'blank',\n    # an exe anywhere (rdil's), instead of out\\<App>-win64's\n    [string] $ExePath = '',", 1)
        assert '$ExePath = ' in s, name
    open(p, 'w', encoding='utf-8').write(s)

p = f'{tools}/open-test.ps1'
s = open(p, encoding='utf-8').read()
if '$ExePath' not in s:
    old = '''$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\\..')).Path
$exe = Join-Path $root 'out\\openprobe-win64\\openprobe.exe\''''
    assert s.count(old) == 1
    s = s.replace(old, '''# an openprobe anywhere (rdil's), instead of out\\openprobe-win64's
param([string] $ExePath = '')
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\\..')).Path
$exe = if ($ExePath) { $ExePath } else { Join-Path $root 'out\\openprobe-win64\\openprobe.exe' }''')
    open(p, 'w', encoding='utf-8').write(s)
