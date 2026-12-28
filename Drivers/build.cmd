@echo off
setlocal
cd /d "%~dp0"
if not defined WDKROOT set "WDKROOT=%ProgramFiles(x86)%\Windows Kits\10"
if not defined VSCMD_VER call "%ProgramFiles%\Microsoft Visual Studio\18\Enterprise\VC\Auxiliary\Build\vcvars64.bat"
set "K=10.0.26100.0"
set "INCLUDE=%WDKROOT%\Include\%K%\km;%WDKROOT%\Include\%K%\km\crt;%WDKROOT%\Include\wdf\kmdf\1.31;%WindowsSdkDir%Include\%K%\shared"
set "LIB=%WDKROOT%\Lib\%K%\km\x64;%WDKROOT%\Lib\wdf\kmdf\x64\1.31"
if not exist ..\out\Drivers mkdir ..\out\Drivers
if not exist ..\out\obj mkdir ..\out\obj
call :make TraceSerial filter.c /DSERIAL_TAP || exit /b 1
call :make TraceUSB filter.c /DUSB_TAP || exit /b 1
call :make TracePair pair.c /DPAIR || exit /b 1
exit /b 0
:make
cl /nologo /c /kernel /GS /O2 /W3 /WX /Zp8 /D_AMD64_ /DAMD64 /D_WIN64 /D_WIN32_WINNT=0x0A00 /DNTDDI_VERSION=0x0A000008 /DKMDF_VERSION_MAJOR=1 /DKMDF_VERSION_MINOR=31 %3 /Fo..\out\obj\%1.obj %2 || exit /b 1
link /nologo /driver /subsystem:native,10.0 /entry:FxDriverEntry /nodefaultlib /integritycheck /dynamicbase /nxcompat /out:..\out\Drivers\%1.sys ..\out\obj\%1.obj wdfdriverentry.lib wdfldr.lib ntoskrnl.lib hal.lib BufferOverflowFastFailK.lib wmilib.lib
exit /b %errorlevel%
