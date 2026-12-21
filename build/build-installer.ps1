# Construye la app (incremental) y compila el instalador con Inno Setup 6.3+.
#   build\build-installer.ps1 [-Engine ..\LQTAC_VS] [-Iscc <ruta a ISCC.exe>]
param([string]$Engine, [string]$Iscc)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$version = (Get-Content -LiteralPath (Join-Path $projectRoot 'package.json') -Raw | ConvertFrom-Json).version

$arguments = @((Join-Path $projectRoot 'build\build-app.cjs'))
if ($Engine) { $arguments += @('--engine', $Engine) }
& node @arguments
if ($LASTEXITCODE -ne 0) { throw 'No se pudo construir la app.' }

if (!$Iscc) {
  $Iscc = @(
    (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
    (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe'),
    (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')
  ) | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
}
if (!$Iscc) { throw 'No se encuentra Inno Setup 6 (ISCC.exe). Instálalo con: winget install JRSoftware.InnoSetup' }

& $Iscc "/DAppVersion=$version" (Join-Path $projectRoot 'installer\VS_Voxi.iss')
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup no pudo compilar el instalador.' }
$setup = Join-Path $projectRoot "release-output\VS_Voxi_Setup_$version.exe"
Write-Host ("Instalador: {0} ({1:N0} MB)" -f $setup, ((Get-Item -LiteralPath $setup).Length / 1MB)) -ForegroundColor Green
