@echo off
rem Double-click or run from cmd: builds dist\AetherFoundry-<version>-windows-x64.zip
rem Extra arguments are forwarded, e.g.  build-windows.cmd -SkipTests -NoZip
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build-windows.ps1" %*
if errorlevel 1 (
  echo.
  echo Build FAILED.
  if "%~1"=="" pause
  exit /b 1
)
if "%~1"=="" pause
