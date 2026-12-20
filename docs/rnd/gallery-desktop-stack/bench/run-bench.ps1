param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string]$VariantPath,
    [int]$RunNumber = 1
)

$ErrorActionPreference = 'Stop'
$benchDir = $PSScriptRoot
$repoRoot = (Resolve-Path (Join-Path $benchDir "..\..\..\..")).Path
Invoke-Expression (Get-Content -Raw (Join-Path $repoRoot ".tools\env-tools.ps1"))

$variantAbs = (Resolve-Path $VariantPath).Path
$adapterPath = Join-Path $variantAbs "bench-adapter.json"
if (-not (Test-Path $adapterPath)) {
    throw "Missing bench-adapter.json in $variantAbs"
}
$adapter = Get-Content $adapterPath -Raw | ConvertFrom-Json
$variantName = $adapter.variant
$isoDate = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
$hostInfo = "$env:PROCESSOR_ARCHITECTURE/Windows-$([System.Environment]::OSVersion.Version.ToString())"

Write-Output "variant=$variantName run=$RunNumber date=$isoDate host=$hostInfo"

$fixturesDir = Join-Path $benchDir "fixtures"
$corpusDir = Join-Path $fixturesDir "corpus"
$gtPath = Join-Path $fixturesDir "ground-truth.json"
$seededDb = Join-Path $fixturesDir "seeded-10k.db"
$verifyJs = Join-Path $benchDir "verify-bench.mjs"

if (-not (Test-Path $gtPath)) {
    throw "Fixtures missing at $fixturesDir; run generate-fixtures.ps1 first."
}
$gt = Get-Content $gtPath -Raw | ConvertFrom-Json

$runTmp = Join-Path $benchDir "tmp\run_${variantName}_${RunNumber}"
if (Test-Path $runTmp) { Remove-Item -Recurse -Force $runTmp }
New-Item -ItemType Directory -Force -Path $runTmp | Out-Null

function Resolve-VariantCmd {
    param([string]$Cmd)
    $candidate = Join-Path $variantAbs $Cmd
    if (Test-Path $candidate) { return $candidate }
    return $Cmd
}

function Invoke-Cli {
    param([string[]]$SubArgs)
    $cmd = Resolve-VariantCmd $adapter.cli_cmd
    $allArgs = @()
    if ($adapter.cli_base_args) { $allArgs += @($adapter.cli_base_args) }
    $allArgs += $SubArgs
    Push-Location $variantAbs
    try {
        $out = & $cmd @allArgs 2>&1
        $code = $LASTEXITCODE
    } finally {
        Pop-Location
    }
    return @{ Code = $code; Output = ($out -join "`n") }
}

function Get-TreeWorkingSetMB {
    param([int]$RootPid)
    $allProcs = Get-CimInstance Win32_Process -ErrorAction SilentlyContinue
    if (-not $allProcs) { return 0 }
    $childrenMap = @{}
    $procMap = @{}
    foreach ($p in $allProcs) {
        $procMap[[int]$p.ProcessId] = $p
        $ppid = [int]$p.ParentProcessId
        if (-not $childrenMap.ContainsKey($ppid)) { $childrenMap[$ppid] = New-Object System.Collections.ArrayList }
        [void]$childrenMap[$ppid].Add([int]$p.ProcessId)
    }
    $visited = New-Object System.Collections.Generic.HashSet[int]
    $queue = New-Object System.Collections.Generic.Queue[int]
    $queue.Enqueue($RootPid)
    [double]$totalBytes = 0
    while ($queue.Count -gt 0) {
        $curr = $queue.Dequeue()
        if ($visited.Add($curr) -and $procMap.ContainsKey($curr)) {
            $totalBytes += [double]$procMap[$curr].WorkingSetSize
            if ($childrenMap.ContainsKey($curr)) {
                foreach ($c in $childrenMap[$curr]) { $queue.Enqueue($c) }
            }
        }
    }
    return [math]::Round($totalBytes / 1MB, 2)
}

function Stop-ProcessTree {
    param([int]$RootPid)
    $allProcs = Get-CimInstance Win32_Process -ErrorAction SilentlyContinue
    if ($allProcs) {
        $children = $allProcs | Where-Object { [int]$_.ParentProcessId -eq $RootPid }
        foreach ($c in $children) { Stop-ProcessTree -RootPid ([int]$c.ProcessId) }
    }
    Stop-Process -Id $RootPid -Force -ErrorAction SilentlyContinue
}

# 1. Cold multi-folder indexing + Live Photo pairing
$indexDb = Join-Path $runTmp "index.db"
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$resIdx = Invoke-Cli @("index", "--corpus", $corpusDir, "--db", $indexDb)
$sw.Stop()
if ($resIdx.Code -ne 0) {
    Write-Output "index_error=$($resIdx.Output)"
    Write-Output "index_throughput=NOT MEASURED"
    Write-Output "live_photo_precision=NOT MEASURED"
    Write-Output "live_photo_recall=NOT MEASURED"
} else {
    $elapsedSec = [math]::Max($sw.Elapsed.TotalSeconds, 0.001)
    $throughput = [math]::Round($gt.total_files / $elapsedSec, 2)
    $verIdx = (& node $verifyJs verify-index $indexDb $corpusDir $gtPath) | ConvertFrom-Json
    Write-Output "index_throughput=$throughput files/sec"
    Write-Output "index_elapsed_sec=$([math]::Round($elapsedSec, 4)) sec"
    Write-Output "index_row_count=$($verIdx.row_count) rows"
    Write-Output "index_leaked_paired_mov=$($verIdx.leaked_videos) count"
    Write-Output "live_photo_precision=$($verIdx.precision) percent"
    Write-Output "live_photo_recall=$($verIdx.recall) percent"
}

# 2. Vanilla-Windows codec coverage (thumbnails for JPG, PNG, HEIC, MOV H.264, MOV HEVC)
$codecManifest = Join-Path $runTmp "codec-manifest.json"
$gt.codec_samples | ConvertTo-Json | Set-Content -Path $codecManifest -Encoding UTF8
$thumbOut = Join-Path $runTmp "thumbs"
New-Item -ItemType Directory -Force -Path $thumbOut | Out-Null
$resCodec = Invoke-Cli @("thumbnails", "--corpus", $corpusDir, "--manifest", $codecManifest, "--out", $thumbOut)
if ($resCodec.Code -ne 0) {
    Write-Output "codec_error=$($resCodec.Output)"
    Write-Output "codec_coverage=0 percent"
} else {
    $passed = 0
    foreach ($s in $gt.codec_samples) {
        $matches = Get-ChildItem -Path $thumbOut -Filter "$($s.kind).*" -ErrorAction SilentlyContinue
        if ($matches -and $matches[0].Length -gt 100) {
            $probe = & ffprobe -hide_banner -v error -select_streams v:0 -show_entries stream=width,height -of csv=p=0 $matches[0].FullName 2>&1
            if ($LASTEXITCODE -eq 0 -and $probe -match '^\d+,\d+') {
                $passed++
            }
        }
    }
    $cov = [math]::Round(($passed / $gt.codec_samples.Count) * 100, 2)
    Write-Output "codec_coverage=$cov percent"
}

# 3. Live Photo playback latency & audio verification
$playCache = Join-Path $runTmp "play-cache"
New-Item -ItemType Directory -Force -Path $playCache | Out-Null
$liveStill = Join-Path $corpusDir ($gt.live_playback_sample.still -replace '/', '\')
$liveVideo = Join-Path $corpusDir ($gt.live_playback_sample.video -replace '/', '\')
$resPlay = Invoke-Cli @("playback-bench", "--still", $liveStill, "--video", $liveVideo, "--cache", $playCache, "--trials", "5")
if ($resPlay.Code -ne 0) {
    Write-Output "playback_error=$($resPlay.Output)"
    Write-Output "live_photo_latency_p95=NOT MEASURED"
    Write-Output "live_photo_audio_verified=false"
} else {
    $jsonLine = ($resPlay.Output -split "`n" | Where-Object { $_.Trim().StartsWith("{") } | Select-Object -Last 1)
    if ($jsonLine) {
        $pb = $jsonLine | ConvertFrom-Json
        $sorted = @($pb.trials_ms | Sort-Object)
        $p95Idx = [math]::Min($sorted.Count - 1, [math]::Ceiling($sorted.Count * 0.95) - 1)
        $p95Val = [math]::Round([double]$sorted[$p95Idx], 2)
        Write-Output "live_photo_latency_p95=$p95Val ms"
        Write-Output "live_photo_audio_verified=$($pb.audio_verified.ToString().ToLower())"
        Write-Output "live_photo_first_frame_verified=$($pb.first_frame_verified.ToString().ToLower())"
    } else {
        Write-Output "live_photo_latency_p95=NOT MEASURED"
    }
}

# 4. Cross-folder deduplication (2-stage size + BLAKE3)
$dedupOut = Join-Path $runTmp "dedup.json"
$swDedup = [System.Diagnostics.Stopwatch]::StartNew()
$resDedup = Invoke-Cli @("dedup", "--corpus", $corpusDir, "--db", $indexDb, "--out", $dedupOut)
$swDedup.Stop()
if ($resDedup.Code -ne 0 -or -not (Test-Path $dedupOut)) {
    Write-Output "dedup_error=$($resDedup.Output)"
    Write-Output "dedup_runtime=NOT MEASURED"
    Write-Output "dedup_recall=NOT MEASURED"
    Write-Output "dedup_false_positives=NOT MEASURED"
} else {
    $verDedup = (& node $verifyJs verify-dedup $dedupOut $gtPath) | ConvertFrom-Json
    Write-Output "dedup_runtime=$([math]::Round($swDedup.Elapsed.TotalSeconds, 4)) sec"
    Write-Output "dedup_recall=$($verDedup.recall) percent"
    Write-Output "dedup_false_positives=$($verDedup.fp) count"
}

# 5. Live folder watch latency (5 creates, 3 renames, 2 deletes = 10 incremental events)
$watchDir = Join-Path $runTmp "watch_folder"
$watchDb = Join-Path $runTmp "watch.db"
$readyFile = Join-Path $runTmp "watch.ready"
New-Item -ItemType Directory -Force -Path $watchDir | Out-Null

$cliExe = Resolve-VariantCmd $adapter.cli_cmd
$watchArgList = @()
if ($adapter.cli_base_args) { $watchArgList += @($adapter.cli_base_args) }
$watchArgList += @("watch", "--dir", $watchDir, "--db", $watchDb, "--ready-file", $readyFile)

$watchProc = Start-Process -FilePath $cliExe -ArgumentList $watchArgList -WorkingDirectory $variantAbs -PassThru -WindowStyle Hidden
$readyDeadline = (Get-Date).AddSeconds(15)
while (-not (Test-Path $readyFile) -and (Get-Date) -lt $readyDeadline -and -not $watchProc.HasExited) {
    Start-Sleep -Milliseconds 50
}

$latencies = New-Object System.Collections.ArrayList
if (Test-Path $readyFile) {
    $sampleJpg = Join-Path $fixturesDir "base_sample.jpg"
    $createdPaths = @()
    # 5 creates
    for ($i = 1; $i -le 5; $i++) {
        $dst = Join-Path $watchDir "watch_drop_$i.jpg"
        $swEvt = [System.Diagnostics.Stopwatch]::StartNew()
        Copy-Item $sampleJpg $dst
        $deadline = (Get-Date).AddSeconds(5)
        $seen = $false
        while ((Get-Date) -lt $deadline) {
            if ((& node $verifyJs watch-check $watchDb $dst exists) -eq "1") { $seen = $true; break }
            Start-Sleep -Milliseconds 15
        }
        $swEvt.Stop()
        if ($seen) { [void]$latencies.Add($swEvt.Elapsed.TotalMilliseconds) } else { [void]$latencies.Add(5000.0) }
        $createdPaths += $dst
        Start-Sleep -Milliseconds 80
    }
    # 3 renames
    for ($i = 0; $i -lt 3; $i++) {
        $oldP = $createdPaths[$i]
        $newP = Join-Path $watchDir "watch_renamed_$($i+1).jpg"
        $swEvt = [System.Diagnostics.Stopwatch]::StartNew()
        Rename-Item -Path $oldP -NewName (Split-Path $newP -Leaf)
        $deadline = (Get-Date).AddSeconds(5)
        $seen = $false
        while ((Get-Date) -lt $deadline) {
            if ((& node $verifyJs watch-check $watchDb $newP exists) -eq "1") { $seen = $true; break }
            Start-Sleep -Milliseconds 15
        }
        $swEvt.Stop()
        if ($seen) { [void]$latencies.Add($swEvt.Elapsed.TotalMilliseconds) } else { [void]$latencies.Add(5000.0) }
        $createdPaths[$i] = $newP
        Start-Sleep -Milliseconds 80
    }
    # 2 deletes
    for ($i = 3; $i -lt 5; $i++) {
        $delP = $createdPaths[$i]
        $swEvt = [System.Diagnostics.Stopwatch]::StartNew()
        Remove-Item -Force $delP
        $deadline = (Get-Date).AddSeconds(5)
        $seen = $false
        while ((Get-Date) -lt $deadline) {
            if ((& node $verifyJs watch-check $watchDb $delP absent) -eq "1") { $seen = $true; break }
            Start-Sleep -Milliseconds 15
        }
        $swEvt.Stop()
        if ($seen) { [void]$latencies.Add($swEvt.Elapsed.TotalMilliseconds) } else { [void]$latencies.Add(5000.0) }
        Start-Sleep -Milliseconds 80
    }
}
Stop-ProcessTree -RootPid $watchProc.Id
if ($latencies.Count -eq 10) {
    $sortedLat = @($latencies | Sort-Object)
    $p95Idx = [math]::Min($sortedLat.Count - 1, [math]::Ceiling($sortedLat.Count * 0.95) - 1)
    Write-Output "watch_latency_p95=$([math]::Round([double]$sortedLat[$p95Idx], 2)) ms"
} else {
    Write-Output "watch_latency_p95=NOT MEASURED"
}

# 6. Desktop GUI idle & active scroll RAM over 10,000-row seeded SQLite timeline
$uiExe = Resolve-VariantCmd $adapter.ui_cmd
$uiArgs = @()
if ($adapter.ui_base_args) { $uiArgs += @($adapter.ui_base_args) }
$uiArgs += @("--db", $seededDb, "--bench-scroll")
$uiOutLog = Join-Path $runTmp "ui-stdout.txt"
$uiErrLog = Join-Path $runTmp "ui-stderr.txt"

$uiProc = Start-Process -FilePath $uiExe -ArgumentList $uiArgs -WorkingDirectory $variantAbs -PassThru -RedirectStandardOutput $uiOutLog -RedirectStandardError $uiErrLog
$uiReady = $false
$uiDeadline = (Get-Date).AddSeconds(20)
while ((Get-Date) -lt $uiDeadline -and -not $uiProc.HasExited) {
    if ((Test-Path $uiOutLog) -and ((Get-Content $uiOutLog -Raw -ErrorAction SilentlyContinue) -match 'UI_READY')) {
        $uiReady = $true
        break
    }
    Start-Sleep -Milliseconds 150
}

if ($uiReady) {
    # Let idle settle for 2.5s then sample idle working set across full process tree
    Start-Sleep -Milliseconds 2500
    $ramIdle = Get-TreeWorkingSetMB -RootPid $uiProc.Id
    # Sample peak full process-tree working set during 5.5s sustained scroll window
    $ramPeak = $ramIdle
    $scrollEnd = (Get-Date).AddSeconds(6.5)
    while ((Get-Date) -lt $scrollEnd -and -not $uiProc.HasExited) {
        $cur = Get-TreeWorkingSetMB -RootPid $uiProc.Id
        if ($cur -gt $ramPeak) { $ramPeak = $cur }
        Start-Sleep -Milliseconds 250
    }
    Stop-ProcessTree -RootPid $uiProc.Id
    Write-Output "ram_idle=$ramIdle MB"
    Write-Output "ram_scroll=$ramPeak MB"
} else {
    Stop-ProcessTree -RootPid $uiProc.Id
    Write-Output "ui_error=UI did not emit UI_READY within 20s"
    if (Test-Path $uiErrLog) { Write-Output "ui_stderr=$((Get-Content $uiErrLog -Raw -ErrorAction SilentlyContinue).Trim())" }
    Write-Output "ram_idle=NOT MEASURED"
    Write-Output "ram_scroll=NOT MEASURED"
}

# 7. Non-destructive safety: Windows Recycle Bin delete + sibling AI edit integrity
$trashDir = Join-Path $runTmp "trash_test"
New-Item -ItemType Directory -Force -Path $trashDir | Out-Null
$tag = "gallery_rnd_${variantName}_r${RunNumber}_$([Guid]::NewGuid().ToString('N').Substring(0,8))"
$trashTargets = @()
for ($i = 1; $i -le 3; $i++) {
    $tp = Join-Path $trashDir "${tag}_$i.jpg"
    Copy-Item (Join-Path $fixturesDir "base_sample.jpg") $tp
    $trashTargets += $tp
}
$resTrash = Invoke-Cli @("trash-test", "--files", ($trashTargets -join ","))
if ($resTrash.Code -ne 0) {
    Write-Output "trash_error=$($resTrash.Output)"
    Write-Output "trash_safety=0 percent"
} else {
    $shell = New-Object -ComObject Shell.Application
    $bin = $shell.NameSpace(0x0a)
    $binNames = @()
    foreach ($item in $bin.Items()) { $binNames += $item.Name }
    $okTrash = 0
    foreach ($tp in $trashTargets) {
        $leaf = Split-Path $tp -Leaf
        $stem = [System.IO.Path]::GetFileNameWithoutExtension($tp)
        if (-not (Test-Path $tp) -and (($binNames -contains $leaf) -or ($binNames -contains $stem))) {
            $okTrash++
        }
    }
    $trashPct = [math]::Round(($okTrash / $trashTargets.Count) * 100, 2)
    Write-Output "trash_safety=$trashPct percent"
}

$sibDir = Join-Path $runTmp "sibling_test"
New-Item -ItemType Directory -Force -Path $sibDir | Out-Null
$sibOrig = Join-Path $sibDir "original_photo.jpg"
Copy-Item (Join-Path $fixturesDir "base_sample.jpg") $sibOrig
$origHashBefore = (Get-FileHash -Algorithm SHA256 $sibOrig).Hash
$sibDb = Join-Path $runTmp "sibling.db"
$resSib = Invoke-Cli @("sibling-test", "--original", $sibOrig, "--db", $sibDb)
if ($resSib.Code -ne 0) {
    Write-Output "sibling_error=$($resSib.Output)"
    Write-Output "sibling_edit_integrity=0 percent"
} else {
    $origHashAfter = (Get-FileHash -Algorithm SHA256 $sibOrig).Hash
    $verSib = (& node $verifyJs verify-sibling $sibDb $sibOrig) | ConvertFrom-Json
    $sibExists = $verSib.sibling_path -and (Test-Path $verSib.sibling_path)
    if ($origHashBefore -eq $origHashAfter -and $verSib.orig_found -and $verSib.sibling_found -and $sibExists) {
        Write-Output "sibling_edit_integrity=100 percent"
    } else {
        Write-Output "sibling_edit_integrity=0 percent"
    }
}

# 8. Shared cross-platform code percentage (static LOC audit)
$totalLoc = 0
$winOnlyLoc = 0
$exts = @('.rs','.ts','.tsx','.js','.jsx','.cs','.axaml','.xaml','.css','.html')
foreach ($sd in $adapter.source_dirs) {
    $fullSd = Join-Path $variantAbs $sd
    if (Test-Path $fullSd) {
        $files = Get-ChildItem -Path $fullSd -Recurse -File | Where-Object { $exts -contains $_.Extension.ToLower() }
        foreach ($f in $files) {
            $lines = Get-Content $f.FullName -ErrorAction SilentlyContinue
            $totalLoc += $lines.Count
            foreach ($l in $lines) {
                if ($l -match 'target_os\s*=\s*"windows"|Microsoft\.VisualBasic|DllImport|win32|OperatingSystem\.IsWindows|process\.platform\s*===\s*.win32.') {
                    $winOnlyLoc++
                }
            }
        }
    }
}
if ($totalLoc -gt 0) {
    $sharedPct = [math]::Round((($totalLoc - $winOnlyLoc) / $totalLoc) * 100, 2)
    Write-Output "shared_code_pct=$sharedPct percent"
    Write-Output "total_poc_loc=$totalLoc lines"
} else {
    Write-Output "shared_code_pct=NOT MEASURED"
}
