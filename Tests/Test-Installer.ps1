# Inspect the installer without running its elevated entry point.
param([string]$Package = "$PSScriptRoot\..\out\TraceDesk-Setup-0.1.0-Lab.exe")
$ErrorActionPreference = 'Stop'
$asm = [Reflection.Assembly]::Load([IO.File]::ReadAllBytes((Resolve-Path $Package).Path))
$names = $asm.GetManifestResourceNames()
if ($names.Count -ne 12 -or 'TraceDesk.exe' -notin $names -or $names -match 'Rust') { throw 'Unexpected resources' }
$type = $asm.GetType('Setup', $true)
$type.GetMethod('Check',[Reflection.BindingFlags]'Static,NonPublic').Invoke($null,@())
$method = $type.GetMethod('NeedsBindingCheck',[Reflection.BindingFlags]'Static,NonPublic')
foreach ($case in @(
    @('TraceSerial',259,$true,$false,$true),
    @('TraceSerial',259,$true,$true,$true),
    @('TraceUSB',259,$true,$false,$true),
    @('TraceSerial',259,$false,$false,$false),
    @('TraceSerial',0,$false,$false,$true),
    @('TraceSerial',0,$false,$true,$false),
    @('TraceUSB',5,$true,$false,$false),
    @('TracePair',259,$true,$false,$false)
)) {
    if ($method.Invoke($null,$case[0..3]) -ne $case[4]) { throw "Unexpected state $case" }
}
'PASS - embedded resources and 8 installer state checks'
