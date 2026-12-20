param(
    [string]$BenchDir = $PSScriptRoot
)
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $BenchDir "..\..\..\..")).Path
Invoke-Expression (Get-Content -Raw (Join-Path $repoRoot ".tools\env-tools.ps1"))
& node (Join-Path $BenchDir "generate-fixtures.mjs") $BenchDir
if ($LASTEXITCODE -ne 0) { throw "Fixture generation failed with exit code $LASTEXITCODE" }
