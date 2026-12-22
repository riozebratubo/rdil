# tools\rdil-install\use.ps1 -- dot-sourced by build.ps1, rdil-install.ps1, variants.ps1 and
# the build-all scripts: rdil-install (this folder's tool, DECISIONS.md D76) run from the working
# tree, built on first use.
#
#     . (Join-Path $rust 'tools\rdil-install\use.ps1')
#     $u = Get-RdilUse -App $dir -Local:$LocalRdil      # version, tree, member, config, target, toolchain
#     Invoke-RdilInstall list

$script:RdilTree = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path

# The tool's own output lines (stdout); what it says on stderr reaches the console. Throws when it
# fails, with what it said.
function Invoke-RdilInstall {
    $toolArgs = @($args)
    $saved = $env:RUSTFLAGS, $env:CARGO_TARGET_DIR, $env:RUSTUP_TOOLCHAIN
    $env:RUSTFLAGS = $null; $env:CARGO_TARGET_DIR = $null; $env:RUSTUP_TOOLCHAIN = $null
    Push-Location $script:RdilTree
    try {
        $eap = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        # (stderr as records, kept apart: Windows PowerShell writes a record redirected to a
        # file as "cargo.exe : ... At line ..." rather than the line itself)
        $errLines = [Collections.Generic.List[string]]::new()
        $out = & cargo run -q -p rdil-install -- @toolArgs 2>&1 | ForEach-Object {
            if ($_ -is [System.Management.Automation.ErrorRecord]) { $errLines.Add("$_") } else { "$_" }
        }
        $code = $LASTEXITCODE
        $said = $errLines -join "`n"
        $ErrorActionPreference = $eap
        if ($code) { throw ("rdil-install $($toolArgs -join ' ') failed:`n" + "$said".Trim()) }
        if ("$said".Trim()) { Write-Host "$said".TrimEnd() }
        return @($out)
    } finally {
        Pop-Location
        $env:RUSTFLAGS, $env:CARGO_TARGET_DIR, $env:RUSTUP_TOOLCHAIN = $saved
    }
}

# Which rdil an app folder builds against (rdil-install use): an object with Version, Selector,
# Tree, Member, Manifest, Package, Target, Toolchain, Config.
function Get-RdilUse([string] $App, [switch] $Local, [string] $ConfigOut = '') {
    $a = @('use', $App)
    if ($Local) { $a += '--local' }
    if ($ConfigOut) { $a += @('--config-out', $ConfigOut) }
    $kv = @{}
    foreach ($line in (Invoke-RdilInstall @a)) {
        $i = "$line".IndexOf('=')
        if ($i -gt 0) { $kv["$line".Substring(0, $i)] = "$line".Substring($i + 1) }
    }
    [pscustomobject]@{
        Version   = $kv['version']
        Selector  = $kv['selector']
        Tree      = $kv['tree'] -replace '/', '\'
        Member    = ($kv['member'] -eq '1')
        Manifest  = $kv['manifest'] -replace '/', '\'
        Package   = $kv['package']
        Target    = $kv['target'] -replace '/', '\'
        Toolchain = $kv['toolchain']
        Config    = $kv['config'] -replace '/', '\'
    }
}

# The cargo arguments that build the app $u describes (after `cargo build`): -p, and for an app
# outside this repository's workspace its manifest and the config that patches rdil in.
function Get-RdilCargoArgs($u) {
    $a = @('-p', $u.Package)
    if (-not $u.Member) { $a += @('--manifest-path', $u.Manifest, '--config', $u.Config) }
    return $a
}

# True for what cargo says about the config's patches when -Zbuild-std resolves the standard
# library's own workspace with them (none of them is std's): "patch `x` was not used in the crate
# graph" and its help paragraph. The app's own graph uses them all.
function Test-RdilPatchNoise([string] $line) {
    return ($line -match 'was not used in the crate graph$' -or $line -match '^help: Check that the patched package version' -or
            $line -match '^\s+(with the dependency requirements\. If the patch|what is locked in the Cargo\.lock file, run|version\. This may also occur with an optional)')
}
