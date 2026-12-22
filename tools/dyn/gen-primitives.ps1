# Writes crates/rdil-ui/src/dynamic_kinds.rs: the dyn primitives' property table, from
# rdilc --dyn-primitives (dilc's emit_dyn_primitives). Run after a property table changes.
#   .\tools\dyn\gen-primitives.ps1
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Push-Location $rust
try {
    cargo build -q -p rdilc
    & .\target\debug\rdilc.exe --dyn-primitives crates\rdil-ui\src\dynamic_kinds.rs
    if ($LASTEXITCODE -ne 0) { throw 'rdilc --dyn-primitives failed' }
} finally { Pop-Location }
