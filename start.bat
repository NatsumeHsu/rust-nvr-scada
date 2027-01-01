@echo off
setlocal DisableDelayedExpansion
cd /d "%~dp0" || exit /b 1
set "APP=target\release\rust-nvr-scada.exe"
if not exist "%APP%" (
    echo Missing release build: %APP%
    goto failed
)

if not defined GSTREAMER_1_0_ROOT_MSVC_X86_64 set "GSTREAMER_1_0_ROOT_MSVC_X86_64=%LOCALAPPDATA%\Gst126\PFiles64\gstreamer\1.0\msvc_x86_64"
set "PATH=%GSTREAMER_1_0_ROOT_MSVC_X86_64%\bin;%PATH%"
where /q gstreamer-1.0-0.dll || (
    echo GStreamer x64 runtime not found. Check GSTREAMER_1_0_ROOT_MSVC_X86_64.
    goto failed
)

echo Starting release build
"%APP%" %*
if errorlevel 1 goto failed
exit /b 0

:failed
pause
exit /b 1
