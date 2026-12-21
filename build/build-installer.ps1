# Compila VS Voxi en modo release, prepara release-output\VS_Voxi y crea el instalador con Inno Setup 6.3+.
#   build\build-installer.ps1 [-Ffmpeg <ffmpeg.exe>] [-Iscc <ISCC.exe>] [-SkipBuild]
# Sin -Ffmpeg busca ..\LQTAC_VS\tools\ffmpeg\bin\ffmpeg.exe (con sus DLL) o descarga la compilación estática
# «essentials» de gyan.dev. La carpeta release-output\VS_Voxi también sirve como portable.
param([string]$Ffmpeg, [string]$Iscc, [switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$conf = Get-Content -LiteralPath (Join-Path $root 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json
$version = $conf.version
$out = Join-Path $root 'release-output\VS_Voxi'

if (!$SkipBuild) {
  Push-Location (Join-Path $root 'src-tauri')
  try { & cargo build --release; if ($LASTEXITCODE -ne 0) { throw 'cargo build falló.' } } finally { Pop-Location }
}
New-Item -ItemType Directory -Path $out, (Join-Path $out 'tools\ffmpeg'), (Join-Path $out 'docs') -Force | Out-Null
Copy-Item -LiteralPath (Join-Path $root 'src-tauri\target\release\vs-voxi.exe') -Destination (Join-Path $out 'VS Voxi.exe') -Force
Copy-Item -LiteralPath (Join-Path $root 'assets\manual-local.pdf') -Destination (Join-Path $out 'docs\manual.pdf') -Force

# FFmpeg: lo único externo que necesita la base.
$ffDir = Join-Path $out 'tools\ffmpeg'
if (!(Test-Path -LiteralPath (Join-Path $ffDir 'ffmpeg.exe'))) {
  if (!$Ffmpeg) {
    $legacy = Join-Path (Split-Path -Parent $root) 'LQTAC_VS\tools\ffmpeg\bin\ffmpeg.exe'
    if (Test-Path -LiteralPath $legacy) { $Ffmpeg = $legacy }
  }
  if ($Ffmpeg) {
    Copy-Item -LiteralPath $Ffmpeg -Destination $ffDir
    # Compilación compartida: copia también sus DLL.
    Get-ChildItem -LiteralPath (Split-Path -Parent $Ffmpeg) -Filter '*.dll' | Copy-Item -Destination $ffDir
  } else {
    $zip = Join-Path $env:TEMP 'ffmpeg-release-essentials.zip'
    Write-Host 'Descargando FFmpeg (gyan.dev, essentials)…'
    Invoke-WebRequest -Uri 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip' -OutFile $zip
    $tmp = Join-Path $env:TEMP ('vsvoxi-ffmpeg-' + [guid]::NewGuid())
    Expand-Archive -LiteralPath $zip -DestinationPath $tmp
    $exe = Get-ChildItem -LiteralPath $tmp -Recurse -Filter 'ffmpeg.exe' | Select-Object -First 1
    Copy-Item -LiteralPath $exe.FullName -Destination $ffDir
    Get-ChildItem -LiteralPath $tmp -Recurse -Filter 'LICENSE*' | Select-Object -First 1 | Copy-Item -Destination $ffDir
    Remove-Item -LiteralPath $tmp -Recurse -Force
  }
}

# Instalador oficial de WebView2 (2 MB): solo se ejecuta si falta en el equipo.
$wv2 = Join-Path $out 'MicrosoftEdgeWebview2Setup.exe'
if (!(Test-Path -LiteralPath $wv2)) {
  try { Invoke-WebRequest -Uri 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $wv2 } catch { Write-Warning 'No se pudo descargar el instalador de WebView2; el instalador no lo incluirá.' }
}
[IO.File]::WriteAllText((Join-Path $out 'build-info.json'), (@{ version = $version; builtAt = (Get-Date).ToString('o') } | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
Write-Host ("Portable listo: {0} ({1:N1} MB)" -f $out, ((Get-ChildItem -LiteralPath $out -Recurse -File | Measure-Object Length -Sum).Sum / 1MB))

if (!$Iscc) {
  $Iscc = @((Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'), (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe'), (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')) | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
}
if (!$Iscc) { throw 'No se encuentra Inno Setup 6 (ISCC.exe). Instálalo con: winget install JRSoftware.InnoSetup' }
& $Iscc "/DAppVersion=$version" (Join-Path $root 'installer\VS_Voxi.iss')
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup no pudo compilar el instalador.' }
$setup = Join-Path $root "release-output\VS_Voxi_Setup_$version.exe"
Write-Host ("Instalador: {0} ({1:N1} MB)" -f $setup, ((Get-Item -LiteralPath $setup).Length / 1MB)) -ForegroundColor Green
