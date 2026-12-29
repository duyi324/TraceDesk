# Run the installed or portable app with the hardware-free simulator.
[CmdletBinding()]
param(
    [string]$App = (Join-Path $PSScriptRoot '..\out\payload\TraceDesk-Rust.exe'),
    [string]$Examples = (Join-Path $PSScriptRoot '..\Rust\examples\Lab'),
    [string]$ReportFolder = (Join-Path ([IO.Path]::GetTempPath()) ('TraceDesk-Lab-' + [Guid]::NewGuid().ToString('N')))
)
$ErrorActionPreference = 'Stop'
$App = (Resolve-Path -LiteralPath $App).Path
$Examples = (Resolve-Path -LiteralPath $Examples).Path
$ReportFolder = [IO.Path]::GetFullPath($ReportFolder)
[void][IO.Directory]::CreateDirectory($ReportFolder)
function Invoke-TraceDeskCase {
    param([string]$Name,[string]$Format,[int]$Code)
    $suite = Join-Path $Examples "$Name.suite.json"
    $report = Join-Path $ReportFolder "$Name.$Format"
    if (Test-Path -LiteralPath $report) { throw "Report already exists $report" }
    $arguments = '--run-suite "{0}" "{1}"' -f $suite,$report
    $process = Start-Process -FilePath $App -ArgumentList $arguments -WindowStyle Hidden -PassThru -Wait
    if ($process.ExitCode -ne $Code) { throw "Unexpected exit code $($process.ExitCode) for $Name" }
    if (!(Test-Path -LiteralPath $report) -or (Get-Item -LiteralPath $report).Length -eq 0) {
        throw "Missing report $report"
    }
    if ($Format -eq 'json') {
        $r = Get-Content -LiteralPath $report -Raw -Encoding UTF8 | ConvertFrom-Json
        if ($Code -eq 0 -and ($r.passed -ne 6 -or $r.failed -ne 0 -or $r.cancelled)) { throw 'Temperature test failed.' }
        if ($Code -eq 1 -and ($r.failed -ne 1 -or $r.results[0].attempts -ne 3)) { throw 'Retry behavior is incorrect.' }
    }
}
Invoke-TraceDeskCase Temperature json 0
Invoke-TraceDeskCase Temperature html 0
Invoke-TraceDeskCase Temperature csv 0
Invoke-TraceDeskCase Timeout json 1
Write-Host "PASS - reports saved to $ReportFolder"
