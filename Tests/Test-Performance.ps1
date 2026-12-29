# Run from PowerShell 7 with the Windows Rust MSVC toolchain. No devices needed.
[CmdletBinding()]
param(
    [ValidateRange(1,10)][int]$Runs = 3,
    [switch]$Offline,
    [string]$OutputPath
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if ($OutputPath) {
    $OutputPath = [IO.Path]::GetFullPath($OutputPath)
    if (Test-Path -LiteralPath $OutputPath) { throw 'Choose a new output file.' }
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($OutputPath))
}
$flags = @('test','--locked','--release','--manifest-path',(Join-Path $root 'Rust\Cargo.toml'))
if ($Offline) { $flags += '--offline' }
$flags += @('million_record_workload','--','--ignored','--nocapture','--test-threads=1')
$measurements = @()
for ($run = 1; $run -le $Runs; $run++) {
    Write-Host "TraceDesk disk workload $run / $Runs"
    $log = & cargo @flags 2>&1
    if ($LASTEXITCODE) { throw ($log -join [Environment]::NewLine) }
    $record = $log | Where-Object { $_ -match 'BENCHMARK \{' } | Select-Object -First 1
    if (!$record) { throw 'Benchmark did not return measurements.' }
    $row = ($record -replace '^.*BENCHMARK ','') | ConvertFrom-Json
    if ($row.rows -ne 1000000 -or $row.writer_missed -ne 0 -or $row.exported_rx -ne 500000) {
        throw 'Capture or export validation failed.'
    }
    $measurements += $row
}
$measurements | Format-Table rows,parts,records_per_second,write_ms,index_rebuild_ms,index_cached_ms,read_page_ms_p95,peak_working_set_mib
if ($OutputPath) {
    $report = [ordered]@{
        generated = (Get-Date).ToString('o')
        target = 'Windows x64, release, synthetic 64-byte packets with bounded producer'
        rust = (& rustc --version)
        results = $measurements
    }
    $stream = [IO.File]::Open($OutputPath, [IO.FileMode]::CreateNew)
    try {
        $bytes = [Text.Encoding]::UTF8.GetBytes(($report | ConvertTo-Json -Depth 5))
        $stream.Write($bytes,0,$bytes.Length)
    } finally { $stream.Dispose() }
    Write-Host "Report saved to $OutputPath"
}
