@echo off
setlocal
echo Lite Assistant - Windows offline runtime check
echo Architecture: %PROCESSOR_ARCHITECTURE%
set "WV=Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
for %%K in (HKLM\SOFTWARE\WOW6432Node HKLM\SOFTWARE HKCU\SOFTWARE) do (
  reg query "%%K\%WV%" /v pv 2>nul && goto webview
)
echo WebView2 Runtime not detected: https://developer.microsoft.com/microsoft-edge/webview2/
:webview
powershell.exe -NoProfile -Command "Get-CimInstance Win32_VideoController | Format-Table Name,DriverVersion"
for %%B in (CPU Vulkan OpenCL) do if exist "%~dp0runtime\llama\%%B\llama-server.exe" (
  echo Checking %%B
  "%~dp0runtime\llama\%%B\llama-server.exe" --list-devices
  if errorlevel 1 echo Check the graphics driver and extract the complete ZIP.
)
if exist "%~dp0runtime\strata" (
  echo Strata CUDA 13 requires a compatible NVIDIA GPU and driver 580.65 or newer.
  nvidia-smi --query-gpu=name,driver_version,memory.total --format=csv
  if errorlevel 1 echo NVIDIA driver not detected. Use llama.cpp CPU or Vulkan instead.
)
if not "%~1"=="--no-pause" pause
