# Crea el instalador de VS Voxi: un único .exe con el programa, FFmpeg, el manual y WebView2 dentro.
#   build\build-installer.ps1 [-Ffmpeg <ffmpeg.exe>] [-SkipBuild]
# Sin -Ffmpeg busca ..\LQTAC_VS\tools\ffmpeg\bin\ffmpeg.exe (con sus DLL) o descarga la compilación
# estática «essentials» de gyan.dev. La carpeta release-output\VS_Voxi también sirve como portable.
# Resultado: release-output\VS_Voxi_Setup_<versión>.exe (instalador y desinstalador, installer\).
param([string]$Ffmpeg, [switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$root = Split-Path -Parent $PSScriptRoot
$conf = Get-Content -LiteralPath (Join-Path $root 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json
$version = $conf.version
$out = Join-Path $root 'release-output\VS_Voxi'
$payload = Join-Path $root 'installer\src-tauri\payload'

Write-Host "`n1/4 Compilando VS Voxi $version…" -ForegroundColor Cyan
if (!$SkipBuild) {
  Push-Location (Join-Path $root 'src-tauri')
  try { & cargo build --release; if ($LASTEXITCODE -ne 0) { throw 'cargo build falló.' } } finally { Pop-Location }
}
if (Test-Path -LiteralPath $out) { Remove-Item -LiteralPath $out -Recurse -Force }
New-Item -ItemType Directory -Path $out, (Join-Path $out 'tools\ffmpeg'), (Join-Path $out 'docs'), $payload -Force | Out-Null
Copy-Item -LiteralPath (Join-Path $root 'src-tauri\target\release\vs-voxi.exe') -Destination (Join-Path $out 'VS Voxi.exe') -Force
Copy-Item -LiteralPath (Join-Path $root 'assets\manual-local.pdf') -Destination (Join-Path $out 'docs\manual.pdf') -Force

Write-Host "`n2/4 FFmpeg…" -ForegroundColor Cyan
# Chocolatey deja en su carpeta bin un acceso directo de pocos KB: se busca el programa real.
if ($Ffmpeg -and $Ffmpeg -match '\\chocolatey\\bin\\') {
  $real = Get-ChildItem -LiteralPath (Join-Path $env:ProgramData 'chocolatey\lib') -Recurse -Filter 'ffmpeg.exe' -ErrorAction SilentlyContinue | Sort-Object Length -Descending | Select-Object -First 1
  $Ffmpeg = if ($real) { $real.FullName } else { $null }
}
if (!$Ffmpeg) {
  $legacy = Join-Path (Split-Path -Parent $root) 'LQTAC_VS\tools\ffmpeg\bin\ffmpeg.exe'
  if (Test-Path -LiteralPath $legacy) { $Ffmpeg = $legacy }
}
$ffDir = Join-Path $out 'tools\ffmpeg'
if ($Ffmpeg) {
  Copy-Item -LiteralPath $Ffmpeg -Destination $ffDir
  # Las compilaciones «shared» llevan DLL al lado.
  Get-ChildItem -LiteralPath (Split-Path -Parent $Ffmpeg) -Filter '*.dll' | Copy-Item -Destination $ffDir
} else {
  $zip = Join-Path $env:TEMP 'ffmpeg-release-essentials.zip'
  Write-Host 'Descargando FFmpeg (gyan.dev)…'
  Invoke-WebRequest -Uri 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip' -OutFile $zip
  $tmp = Join-Path $env:TEMP ('vsvoxi-ffmpeg-' + [guid]::NewGuid())
  Expand-Archive -LiteralPath $zip -DestinationPath $tmp
  $exe = Get-ChildItem -LiteralPath $tmp -Recurse -Filter 'ffmpeg.exe' | Select-Object -First 1
  Copy-Item -LiteralPath $exe.FullName -Destination $ffDir
  Remove-Item -LiteralPath $tmp -Recurse -Force
}
$ffSize = (Get-Item -LiteralPath (Join-Path $ffDir 'ffmpeg.exe')).Length
if ($ffSize -lt 5MB -and !(Get-ChildItem -LiteralPath $ffDir -Filter '*.dll')) { throw ("ffmpeg.exe ocupa {0:N0} KB: parece un acceso directo, no el programa. Indica el ffmpeg.exe real con -Ffmpeg." -f ($ffSize / 1KB)) }
& (Join-Path $ffDir 'ffmpeg.exe') -hide_banner -version | Select-Object -First 1

# Instalador oficial de WebView2 (2 MB): lo usa el instalador si falta y se deja junto al programa.
$wv2 = Join-Path $payload 'webview2-setup.exe'
Invoke-WebRequest -Uri 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $wv2
New-Item -ItemType Directory -Path (Join-Path $out 'tools\webview2') -Force | Out-Null
Copy-Item -LiteralPath $wv2 -Destination (Join-Path $out 'tools\webview2\MicrosoftEdgeWebview2Setup.exe') -Force
[IO.File]::WriteAllText((Join-Path $out 'build-info.json'), (@{ version = $version; builtAt = (Get-Date).ToString('o') } | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
Write-Host ("Portable listo: {0} ({1:N1} MB)" -f $out, ((Get-ChildItem -LiteralPath $out -Recurse -File | Measure-Object Length -Sum).Sum / 1MB))

Write-Host "`n3/4 Empaquetando VS Voxi dentro del instalador…" -ForegroundColor Cyan
# Rutas con «/» dentro del zip (Compress-Archive de Windows PowerShell 5 usa «\»). El instalador
# coloca WebView2 por su cuenta, así que no va dos veces.
$zipPath = Join-Path $payload 'vsvoxi.zip'
if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
$archive = [IO.Compression.ZipFile]::Open($zipPath, 'Create')
try {
  Get-ChildItem -LiteralPath $out -Recurse -File | Where-Object { $_.FullName -notlike '*\tools\webview2\*' } | ForEach-Object {
    $name = $_.FullName.Substring($out.Length + 1).Replace('\', '/')
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $_.FullName, $name, [IO.Compression.CompressionLevel]::Optimal)
  }
} finally { $archive.Dispose() }
[IO.File]::WriteAllText((Join-Path $payload 'version.txt'), "$version`n", [Text.UTF8Encoding]::new($false))
Write-Host ("Carga: {0:N1} MB" -f ((Get-Item -LiteralPath $zipPath).Length / 1MB))

Write-Host "`n4/4 Compilando el instalador…" -ForegroundColor Cyan
Push-Location (Join-Path $root 'installer\src-tauri')
try { & cargo build --release; if ($LASTEXITCODE -ne 0) { throw 'No se pudo compilar el instalador.' } } finally { Pop-Location }
$setup = Join-Path $root "release-output\VS_Voxi_Setup_$version.exe"
Copy-Item -LiteralPath (Join-Path $root 'installer\src-tauri\target\release\instalar-vs-voxi.exe') -Destination $setup -Force
Write-Host ("`nInstalador: {0} ({1:N1} MB)" -f $setup, ((Get-Item -LiteralPath $setup).Length / 1MB)) -ForegroundColor Green
