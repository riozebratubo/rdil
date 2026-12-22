# tools\variants.ps1 -- a project's variants, as its Cargo.toml lists them (DIL's tools\variants.ps1):
#
#     [package.metadata.rdil]
#     variants = ["${DIL_STYLES}"]        # every style (RDIL_STYLES too)
#     variants = ["lite", "full"]
#
# Dot-source it and call Get-RdilVariants <project dir>. build.ps1 -Variant all and build.sh
# --variant all ask tools\rdil-install the same thing (`rdil-install variants <dir>`), as the app's
# build script does (rdilc::build::variants) when it refuses a variant the list does not name.

. (Join-Path $PSScriptRoot 'rdil-install\use.ps1')

function Get-RdilVariants([string] $projectDir) {
    return @(Invoke-RdilInstall variants $projectDir)
}
