# tools\rdil-apps.ps1 -- the apps the build-all scripts build (DIL's tools\windows\dil-manifest.ps1).
# Dot-source it, then:
#
#     Find-RdilApps <rust dir> <platform>      # [pscustomobject]@{ Dir; Variant; Name }
#
# An app is a folder with a Cargo.toml under samples\ (at any depth, target folders skipped), and
# under an apps folder when one is given (-AppsDir). It is built for a platform when its
# Manifest.json's "platforms" lists it, or, with no such list, when it has that platform's own
# manifest (WindowsManifest.json, AndroidManifest.xml, LinuxManifest.json, MacManifest.json). Once
# more for each variant it has a platform manifest for (WindowsManifest.<variant>.json, ...).

$script:RdilPlatformManifest = @{
    windows = @('WindowsManifest', '.json')
    android = @('AndroidManifest', '.xml')
    linux   = @('LinuxManifest', '.json')
    macos   = @('MacManifest', '.json')
}

# Manifest.json's "platforms", or $null when it says none.
function Get-RdilManifestPlatforms([string] $dir) {
    $f = Join-Path $dir 'Manifest.json'
    if (-not (Test-Path -LiteralPath $f)) { return $null }
    try { $j = Get-Content -LiteralPath $f -Raw -Encoding UTF8 | ConvertFrom-Json } catch { return $null }
    if ($null -eq $j.platforms) { return $null }
    return @($j.platforms | ForEach-Object { "$_" })
}

# '' (the plain build) when the app has the platform's manifest or a central one, then each variant
# it has a manifest of its own for.
function Get-RdilAppVariants([string] $dir, [string] $platform) {
    $stem, $ext = $script:RdilPlatformManifest[$platform]
    $out = @()
    if ((Test-Path -LiteralPath (Join-Path $dir "$stem$ext")) -or (Test-Path -LiteralPath (Join-Path $dir 'Manifest.json'))) { $out += '' }
    foreach ($m in (Get-ChildItem -LiteralPath $dir -Filter "$stem.*$ext" -File -ErrorAction SilentlyContinue)) {
        $v = $m.Name.Substring($stem.Length + 1)
        $v = $v.Substring(0, $v.Length - $ext.Length)
        if ($v) { $out += $v }
    }
    return $out
}

function Test-RdilAppFor([string] $dir, [string] $platform) {
    $platforms = Get-RdilManifestPlatforms $dir
    if ($null -ne $platforms) { return ($platforms -contains $platform) }
    $stem, $ext = $script:RdilPlatformManifest[$platform]
    return (Test-Path -LiteralPath (Join-Path $dir "$stem$ext"))
}

# $appsDir: an optional folder of more apps, each labelled from that folder.
# -AppsOnly: only $appsDir's apps (no samples): what an apps folder's own tools build and list.
function Find-RdilApps([string] $rust, [string] $platform, [string] $appsDir = '', [switch] $AppsOnly) {
    if (-not $script:RdilPlatformManifest.ContainsKey($platform)) { throw "no platform $platform (one of: $($script:RdilPlatformManifest.Keys -join ', '))" }
    $dirs = @()
    foreach ($group in @(if (-not $AppsOnly) { 'samples' })) {
        $g = Join-Path $rust $group
        if (-not (Test-Path $g)) { continue }
        $dirs += @(Get-ChildItem -LiteralPath $g -Filter 'Cargo.toml' -File -Recurse -Depth 3 -ErrorAction SilentlyContinue |
            Where-Object { ('\' + $_.DirectoryName.Substring($g.Length).TrimStart('\') + '\') -notmatch '\\(target|build|out)\\' } | ForEach-Object { $_.DirectoryName })
    }
    if ($appsDir -and (Test-Path -LiteralPath $appsDir)) {
        $g = (Resolve-Path -LiteralPath $appsDir).Path
        $dirs += @(Get-ChildItem -LiteralPath $g -Filter 'Cargo.toml' -File -Recurse -Depth 3 -ErrorAction SilentlyContinue |
            Where-Object { ('\' + $_.DirectoryName.Substring($g.Length).TrimStart('\') + '\') -notmatch '\\(target|build|out|tests|tools)\\' } | ForEach-Object { $_.DirectoryName })
    }
    $appsBase = if ($appsDir -and (Test-Path -LiteralPath $appsDir)) { (Resolve-Path -LiteralPath $appsDir).Path } else { '' }
    $out = @()
    foreach ($d in ($dirs | Select-Object -Unique)) {
        if (-not (Test-RdilAppFor $d $platform)) { continue }
        $rel = if ($d.StartsWith($rust + '\', [StringComparison]::OrdinalIgnoreCase)) { $d.Substring($rust.Length).TrimStart('\') }
               elseif ($appsBase -and $d.StartsWith($appsBase + '\', [StringComparison]::OrdinalIgnoreCase)) { $d.Substring($appsBase.Length).TrimStart('\') }
               else { $d }
        foreach ($v in (Get-RdilAppVariants $d $platform)) {
            $out += [pscustomobject]@{ Dir = $d; Variant = $v; Name = $(if ($v) { "$rel ($v)" } else { $rel }) }
        }
    }
    return $out
}
