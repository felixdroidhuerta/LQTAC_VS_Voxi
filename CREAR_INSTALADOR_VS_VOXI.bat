@echo off
setlocal
cd /d "%~dp0"
rem Construye la app y el instalador ligero (necesita Node.js, pnpm y Inno Setup 6).
if not exist node_modules\electron call pnpm install
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0build\build-installer.ps1" %*
pause
