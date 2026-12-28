[CmdletBinding()]
param([switch]$Package,[switch]$Offline,[string]$WdkRoot=$env:WDKROOT,[string]$Certificate='E4CC0E01EE7C60C74B8712D3E8F23C1252998534')
$ErrorActionPreference='Stop'
$sdk=Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits\10'
if(!$WdkRoot){$WdkRoot=$sdk}
$env:WDKROOT=$WdkRoot
$tools='10.0.26100.0'
$sign=Join-Path $sdk "bin\$tools\x64\signtool.exe"
$cat=Join-Path $WdkRoot "bin\$tools\x86\Inf2Cat.exe"
$verify=Join-Path $WdkRoot "tools\$tools\x64\InfVerif.exe"
function Invoke-TraceSign([string]$File){
 & $sign sign /fd SHA256 /s My /sha1 $Certificate $File
 if($LASTEXITCODE){throw "Sign failed $File"}
}
Push-Location $PSScriptRoot
try{
 $out=Join-Path $PSScriptRoot 'out'
 if(!$env:CARGO_TARGET_DIR){$env:CARGO_TARGET_DIR=Join-Path $out 'target'}
 $target=[IO.Path]::GetFullPath($env:CARGO_TARGET_DIR)
 $flags=@('--locked','--release','--manifest-path','Rust/Cargo.toml')
 if($Offline){$flags+='--offline'}
 & cargo test @flags
 if($LASTEXITCODE){throw 'Rust tests failed'}
 & cargo build @flags
 if($LASTEXITCODE){throw 'Rust build failed'}
 & .\Drivers\build.cmd
 if($LASTEXITCODE){throw 'WDK build failed'}
 $drivers='TraceSerial','TraceUSB','TracePair'
 $payload=Join-Path $out 'payload'
 New-Item -ItemType Directory $payload -Force|Out-Null
 Copy-Item "$target\release\TraceDesk-Rust.exe" $payload -Force
 Copy-Item docs/Guide.txt $payload -Force
 if($Package){
  $cert=Get-Item -LiteralPath "Cert:\CurrentUser\My\$Certificate"
  if(!$cert.HasPrivateKey){throw 'Missing signing key'}
  [IO.File]::WriteAllBytes("$payload\TraceDesk-Lab.cer",$cert.Export([Security.Cryptography.X509Certificates.X509ContentType]::Cert))
  Invoke-TraceSign "$payload\TraceDesk-Rust.exe"
 }
 foreach($d in $drivers){
  $folder=Join-Path $out "packages\$d"
  New-Item -ItemType Directory $folder -Force|Out-Null
  Copy-Item "Drivers\$d.inf","$out\Drivers\$d.sys" $folder -Force
  & $verify /w "$folder\$d.inf"
  if($LASTEXITCODE){throw "$d InfVerif"}
  if($Package){Invoke-TraceSign "$folder\$d.sys"}
  & $cat "/driver:$folder" /os:10_VB_X64,10_GE_X64
  if($LASTEXITCODE){throw "$d Inf2Cat"}
  if($Package){Invoke-TraceSign "$folder\$d.cat"}
  foreach($ext in 'inf','cat','sys'){Copy-Item "$folder\$d.$ext" $payload -Force}
 }
 if(!$Package){return}
 $cs=Get-Content Installer\Setup.cs -Raw -Encoding utf8
 $cs.Replace('E4CC0E01EE7C60C74B8712D3E8F23C1252998534',$cert.Thumbprint)|Set-Content "$out\Setup.cs" -Encoding utf8BOM
 $resources=foreach($f in @('Guide.txt','TraceDesk-Rust.exe','TraceDesk-Lab.cer')+@($drivers|ForEach-Object{"$_.inf";"$_.sys";"$_.cat"})){"/resource:$payload\$f,$($f.Replace('TraceDesk-Rust.exe','TraceDesk.exe'))"}
 $exe="$out\TraceDesk-Setup-0.1.0-Lab.exe"
 & "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /platform:x64 /target:winexe /win32icon:Rust\assets\TraceDesk.ico /win32manifest:Installer\admin.manifest "/out:$exe" @resources "$out\Setup.cs"
 if($LASTEXITCODE){throw 'Installer build failed'}
 Invoke-TraceSign $exe
 Write-Output $exe
}finally{Pop-Location}
