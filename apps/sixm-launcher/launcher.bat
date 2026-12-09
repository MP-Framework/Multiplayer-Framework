@echo off
setlocal
if not exist "%~dp0sixm-launcher.exe" (
  echo Extract the full SixM Launcher ZIP before running this file.
  pause
  exit /b 2
)
"%~dp0sixm-launcher.exe" %*
set "code=%errorlevel%"
if not "%code%"=="0" pause
exit /b %code%
