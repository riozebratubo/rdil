<#
.SYNOPSIS
    R15's tests, which are scripts rather than rdil-test programs (DIL runs the same kind
    from tests\*\*.ps1): the formatter's and the linter's cases, the debug-lines map, the
    language server, the DAP proxy, and the Zed extension's type check.

.DESCRIPTION
    Builds rdilc and rdil-dap (dev) and the debug-lines probe (profile rdbg) once, then runs:

      format-cases    tests\tooling-format-lint\format-cases.py   the formatter's cases
      lint-cases      tests\tooling-format-lint\lint-cases.py     the linter's cases
      debugger-lines  tests\debugger-lines\golden_check.py        the probe's .dilmap vs golden,
                      + check_lines.py on the built probe         every marked line in its PDB
      lsp             zed\tools\lsp-smoke.py                      rdilc --lsp as an editor drives it
      dap             debugger\dap\tests\dap_session.py           a debug session through rdil-dap
                                                                  (the probe's window opens for it)
      zed-extension   cargo check in zed\extension                the launcher compiles

    -Only names some of them. The whole-repo comparisons with dilc are tools\tooling\
    format_diff.py and lint_diff.py (minutes; they need DIL's build\dilc).

.EXAMPLE
    .\tests\tooling.ps1
    .\tests\tooling.ps1 -Only lsp,dap
#>
param([string[]] $Only)

$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent $PSScriptRoot
$Only = @($Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
$want = { param($n) $Only.Count -eq 0 -or $Only -contains $n }

Push-Location $rust
try {
    $ErrorActionPreference = 'Continue'
    & cargo build -p rdilc -p rdil-dap 2>&1 | Select-String -Pattern '^(error|warning)' | ForEach-Object { "$_" }
    if ((& $want 'debugger-lines') -or (& $want 'dap')) {
        & cargo build -p debugger-lines --profile rdbg 2>&1 | Select-String -Pattern '^(error|warning)' | ForEach-Object { "$_" }
    }
    $ErrorActionPreference = 'Stop'
} finally { Pop-Location }

$results = [ordered]@{}
function Run([string] $name, [scriptblock] $body) {
    if (-not (& $want $name)) { return }
    Write-Host "== $name" -ForegroundColor Cyan
    $global:LASTEXITCODE = 0
    $out = & $body 2>&1 | ForEach-Object { "$_" }
    $code = $LASTEXITCODE
    $out | Select-Object -Last 12 | ForEach-Object { "   $_" }
    $results[$name] = $code
}

Run 'format-cases' { python (Join-Path $rust 'tests\tooling-format-lint\format-cases.py') }
Run 'lint-cases' { python (Join-Path $rust 'tests\tooling-format-lint\lint-cases.py') }
Run 'debugger-lines' {
    python (Join-Path $rust 'tests\debugger-lines\golden_check.py')
    if ($LASTEXITCODE) { return }
    $map = Get-ChildItem (Join-Path $rust 'target\rdbg\build\debugger-lines') -Recurse -Filter 'kinds.rs.dilmap' | Sort-Object LastWriteTime | Select-Object -Last 1
    python (Join-Path $rust 'tests\debugger-lines\check_lines.py') (Join-Path $rust 'tests\debugger-lines\kinds\kinds.dil') $map.FullName (Join-Path $rust 'target\rdbg\debugger-lines.exe')
}
Run 'lsp' { python (Join-Path $rust 'zed\tools\lsp-smoke.py') }
Run 'dap' { python (Join-Path $rust 'debugger\dap\tests\dap_session.py') }
Run 'zed-extension' {
    Push-Location (Join-Path $rust 'zed\extension')
    try { cargo check --offline 2>&1 | Select-String -Pattern '^(error|warning)|Finished' } finally { Pop-Location }
}

Write-Host ''
$failed = 0
foreach ($k in $results.Keys) {
    $ok = $results[$k] -eq 0
    if (-not $ok) { $failed++ }
    '{0,-16} {1}' -f $k, $(if ($ok) { 'PASS' } else { "FAIL ($($results[$k]))" })
}
exit $failed
