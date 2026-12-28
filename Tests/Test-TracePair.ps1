#Requires -RunAsAdministrator
param([ValidateRange(1,999)][int[]]$Ports = @(11,12,13,14), [switch]$CheckOnly)
$ErrorActionPreference='Stop'
if (!$Ports.Count -or $Ports.Count % 2 -or ($Ports | Sort-Object -Unique).Count -ne $Ports.Count) {throw 'Expected unique COM numbers in pairs'}
if (!('TracePairProbe' -as [type])) {
Add-Type -TypeDefinition @"
using System;
using System.Text;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class TracePairProbe {
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern uint QueryDosDevice(string name,StringBuilder buf,int size);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern SafeFileHandle CreateFile(string name,uint access,uint share,IntPtr sa,uint mode,uint flags,IntPtr template);
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool ReadFile(SafeFileHandle h,byte[] buf,int size,out int count,IntPtr ov);
    public static void Check(int port,int peer) {
        var buf=new StringBuilder(2048);
        if(QueryDosDevice("COM"+port,buf,buf.Capacity)==0 || buf.ToString()!=@"\Device\TracePairV"+port+"_"+peer)
            throw new Exception("Missing or wrong virtual pair COM"+port+" / COM"+peer);
    }
    public static SafeFileHandle Tap(int n) {
        var h=CreateFile(@"\\.\TracePairTap"+n,0x80000000,0,IntPtr.Zero,3,0,IntPtr.Zero);
        if(h.IsInvalid) throw new Win32Exception();
        return h;
    }
    public static void Verify(SafeFileHandle h,int rx,int value) {
        var b=new byte[4120]; int n;
        if(!ReadFile(h,b,b.Length,out n,IntPtr.Zero)) throw new Win32Exception();
        if(n!=4120 || BitConverter.ToInt32(b,20)!=rx || BitConverter.ToInt32(b,16)!=1 || b[24]!=value)
            throw new Exception("Unexpected tap direction or payload");
    }
}
"@
}
for($i=0;$i -lt $Ports.Count;$i++){
    [TracePairProbe]::Check($Ports[$i],$Ports[($i -bxor 1)])
}
if($CheckOnly){Write-Output 'PASS - all virtual mappings present';return}
$serial=@()
$taps=@()
try {
    foreach($p in $Ports){
        $taps += [TracePairProbe]::Tap($p)
        $serial += [System.IO.Ports.SerialPort]::new("COM$p",115200)
        $serial[-1].ReadTimeout=1500
        $serial[-1].WriteTimeout=1500
        $serial[-1].Open()
    }
    for($i=0;$i -lt $Ports.Count;$i++){
        $serial[$i].Write([byte[]]@(65+$i),0,1)
    }
    for($i=0;$i -lt $Ports.Count;$i++){
        $peer=$i -bxor 1
        if($serial[$i].ReadByte() -ne (65+$peer)){throw "Wrong payload on COM$($Ports[$i])"}
        foreach($src in @($i,$peer) | Sort-Object){
            [TracePairProbe]::Verify($taps[$i],[int]($src -ne $i),(65+$src))
        }
    }
    Write-Output 'PASS - simultaneous bidirectional transfer and RX/TX taps'
} finally {
    foreach($s in $serial){$s.Dispose()}
    foreach($h in $taps){$h.Dispose()}
}
