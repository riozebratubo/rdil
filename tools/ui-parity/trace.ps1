# One script through both runners with UI_DETAIL=1, and the first lines where they differ:
# the ops, and what each render and check counted and hashed to. -Verts adds every vertex
# (as bits: the two runtimes print a float differently) and command of each render.
#   .\trace.ps1 u0003 [-Context 6]
param([Parameter(Mandatory)][string]$Name, [int]$Context = 6, [switch]$Verts)
$here = $PSScriptRoot
$rust = Resolve-Path (Join-Path $here '..\..')
$script = Join-Path $here "out\scripts\$Name.txt"
$env:UI_DETAIL = '1'
$env:UI_VERTS = $Verts ? '1' : $null
$keep = $Verts ? '^(>|render:|check:|v [0-9a-f]{8} [0-9a-f]{8} [0-9a-f]{8} [0-9a-f]{8} [0-9a-f]{8}|cmd)' : '^(>|render:|check:)'
$a = @($script | & (Join-Path $here 'out\cpp\Release\ui_run.exe') 2>&1 | Where-Object { $_ -is [System.Management.Automation.ErrorRecord] } | ForEach-Object { "$_" } | Where-Object { $_ -match $keep } | ForEach-Object { $_ -replace '  \(.*\)$', '' })
$b = @($script | & (Join-Path $rust 'target\release\examples\ui_run.exe') 2>&1 | Where-Object { $_ -is [System.Management.Automation.ErrorRecord] } | ForEach-Object { "$_" } | Where-Object { $_ -match $keep } | ForEach-Object { $_ -replace '  \(.*\)$', '' })
$env:UI_DETAIL = $null
$a | Set-Content (Join-Path $here 'out\trace-dil.txt')
$b | Set-Content (Join-Path $here 'out\trace-rdil.txt')
for ($i = 0; $i -lt [Math]::Max($a.Count, $b.Count); $i++) {
    if ($a[$i] -ne $b[$i]) {
        $from = [Math]::Max(0, $i - $Context)
        for ($k = $from; $k -lt $i; $k++) { "  $($a[$k])" }
        "dil : $($a[$i])"
        "rdil: $($b[$i])"
        return
    }
}
"the same: $($a.Count) lines"
