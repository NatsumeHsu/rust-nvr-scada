@echo off
setlocal DisableDelayedExpansion
cd /d "%~dp0" || exit /b 1
if not defined GSTREAMER_1_0_ROOT_MSVC_X86_64 set "GSTREAMER_1_0_ROOT_MSVC_X86_64=%LOCALAPPDATA%\Gst126\PFiles64\gstreamer\1.0\msvc_x86_64"
set "PATH=%GSTREAMER_1_0_ROOT_MSVC_X86_64%\bin;%PATH%"
echo Starting the simulated water works. Press Ctrl+C to stop.
uv run --no-project --python 3.11 python tests\plant_sim.py
