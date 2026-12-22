# Prepara desde cero la transcripción local de VS Voxi: Whisper.cpp y faster-whisper con el modelo small.
#
#   build\build-stt.ps1 -Output <carpeta> [-Python311 <python.exe>] [-WhisperVersion v1.9.2]
#
# Whisper.cpp v1.9.2 es la última versión estable que publica ejecutables: desde la 1.9.4 solo lleva código.
#
# Crea en <carpeta> la estructura que espera build-components.ps1 (-Stt <carpeta> -Only stt):
#   bin\Release\whisper-cli.exe               Whisper.cpp oficial para CPU x64, con sus DLL
#   models\ggml-small.bin                     modelo small para Whisper.cpp
#   faster\bin\lqtac-faster-whisper.exe       engine-src\stt empaquetado con PyInstaller
#   faster\models\small                       modelo small para faster-whisper
#   licenses\                                 licencias de motores, bibliotecas y modelos
param(
  [Parameter(Mandatory)][string]$Output,
  [string]$Python311 = 'py -3.11',
  [string]$WhisperVersion = 'v1.9.2',
  [string]$GgmlRevision = '5359861c739e955e79d9a303bcbc70fb988958b1',
  [string]$FasterRevision = '536b0662742c02347bc0e980a01041f333bce120'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$source = Join-Path $root 'engine-src\stt'
$work = Join-Path ([IO.Path]::GetTempPath()) ('vsvoxi-stt-' + [guid]::NewGuid())
$release = Join-Path $Output 'bin\Release'
$fasterBin = Join-Path $Output 'faster\bin'
$fasterModel = Join-Path $Output 'faster\models\small'
$licenses = Join-Path $Output 'licenses'
function Invoke-Checked([string]$what, [scriptblock]$block) { & $block; if ($LASTEXITCODE -ne 0) { throw "$what falló (código $LASTEXITCODE)" } }
function Get-File([string]$url, [string]$path, [string]$sha256) {
  Invoke-WebRequest -Uri $url -OutFile $path -MaximumRetryCount 3 -RetryIntervalSec 10
  if ($sha256 -and (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $sha256) { throw "El SHA-256 de $url no coincide" }
}
New-Item -ItemType Directory -Path $work, $release, (Join-Path $Output 'models'), (Split-Path -Parent $fasterBin), $fasterModel, $licenses -Force | Out-Null

Write-Host "`n1/4 Whisper.cpp $WhisperVersion…" -ForegroundColor Cyan
$headers = @{ 'User-Agent' = 'VS-Voxi' }
if ($env:GH_TOKEN) { $headers['Authorization'] = "Bearer $env:GH_TOKEN" }
$info = Invoke-RestMethod -Uri "https://api.github.com/repos/ggml-org/whisper.cpp/releases/tags/$WhisperVersion" -Headers $headers
$asset = $info.assets | Where-Object name -eq 'whisper-bin-x64.zip'
if (!$asset) { throw "Whisper.cpp $WhisperVersion no publica whisper-bin-x64.zip" }
$zip = Join-Path $work $asset.name
Get-File $asset.browser_download_url $zip ($asset.digest -replace '^sha256:', '')
Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $work 'whisper')
$cli = Get-ChildItem -LiteralPath (Join-Path $work 'whisper') -Recurse -Filter 'whisper-cli.exe' | Select-Object -First 1
if (!$cli) { throw 'El ZIP de Whisper.cpp no contiene whisper-cli.exe' }
# Solo el transcriptor y sus DLL: SDL2 es para los ejemplos con micrófono.
Copy-Item -LiteralPath $cli.FullName -Destination $release
Get-ChildItem -LiteralPath $cli.DirectoryName -Filter '*.dll' | Where-Object Name -ne 'SDL2.dll' | Copy-Item -Destination $release
# Runtime de Visual C++ y OpenMP, por si el equipo no lo tiene.
foreach ($dll in 'msvcp140.dll', 'vcomp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') { if (!(Test-Path -LiteralPath (Join-Path $release $dll))) { Copy-Item -LiteralPath (Join-Path $env:SystemRoot "System32\$dll") -Destination $release } }

Write-Host "`n2/4 faster-whisper…" -ForegroundColor Cyan
$venv = Join-Path $work 'venv'
if (Test-Path -LiteralPath $Python311) { Invoke-Checked 'Crear el entorno' { & $Python311 -m venv $venv } }
else { Invoke-Checked 'Crear el entorno' { Invoke-Expression "$Python311 -m venv `"$venv`"" } }
$py = Join-Path $venv 'Scripts\python.exe'
Invoke-Checked 'Instalar faster-whisper' { & $py -m pip install --disable-pip-version-check --no-deps -r (Join-Path $source 'requirements.txt') }
Invoke-Checked 'Empaquetar lqtac-faster-whisper' {
  & $py -m PyInstaller --noconfirm --onedir --console --name lqtac-faster-whisper --collect-binaries ctranslate2 --exclude-module av --exclude-module onnxruntime `
    --distpath (Join-Path $work 'dist') --workpath (Join-Path $work 'build') --specpath $work (Join-Path $source 'faster_whisper_cli.py')
}
Copy-Item -LiteralPath (Join-Path $work 'dist\lqtac-faster-whisper') -Destination $fasterBin -Recurse
foreach ($dll in 'msvcp140.dll', 'vcomp140.dll') { if (!(Get-ChildItem -LiteralPath $fasterBin -Recurse -Filter $dll)) { Copy-Item -LiteralPath (Join-Path $env:SystemRoot "System32\$dll") -Destination (Join-Path $fasterBin '_internal') } }

Write-Host "`n3/4 Modelos y licencias…" -ForegroundColor Cyan
$hf = 'https://huggingface.co'
Get-File "$hf/ggerganov/whisper.cpp/resolve/$GgmlRevision/ggml-small.bin" (Join-Path $Output 'models\ggml-small.bin') '1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b'
Get-File "$hf/Systran/faster-whisper-small/resolve/$FasterRevision/model.bin" (Join-Path $fasterModel 'model.bin') '3e305921506d8872816023e4c273e75d2419fb89b24da97b4fe7bce14170d671'
foreach ($file in 'config.json', 'tokenizer.json', 'vocabulary.txt') { Get-File "$hf/Systran/faster-whisper-small/resolve/$FasterRevision/$file" (Join-Path $fasterModel $file) }
Get-File "https://raw.githubusercontent.com/ggml-org/whisper.cpp/$WhisperVersion/LICENSE" (Join-Path $licenses 'LICENSE-whisper.cpp.txt')
Get-File 'https://raw.githubusercontent.com/openai/whisper/main/LICENSE' (Join-Path $licenses 'LICENSE-modelos-Whisper.txt')
foreach ($info in Get-ChildItem -LiteralPath (Join-Path $venv 'Lib\site-packages') -Directory -Filter '*.dist-info') {
  foreach ($file in Get-ChildItem -LiteralPath $info.FullName -Recurse -File | Where-Object Name -match '^(LICEN[CS]E|COPYING|NOTICE)') { Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $licenses "$($info.BaseName)-$($file.Name).txt") -Force }
}

Write-Host "`n4/4 Prueba de transcripción…" -ForegroundColor Cyan
# Como la app: rutas relativas a la carpeta de cada ejecutable.
$wav = Join-Path $Output 'prueba.wav'
Get-File "https://raw.githubusercontent.com/ggml-org/whisper.cpp/$WhisperVersion/samples/jfk.wav" $wav '59dfb9a4acb36fe2a2affc14bacbee2920ff435cb13cc314a08c13f66ba7860e'
Push-Location $release
try { Invoke-Checked 'Transcribir con Whisper.cpp' { & .\whisper-cli.exe -m '..\..\models\ggml-small.bin' -f '..\..\prueba.wav' -l auto -t 4 -ng -osrt -of '..\..\prueba-cpp' -pp -ml 80 -sow } } finally { Pop-Location }
Push-Location $fasterBin
try { Invoke-Checked 'Transcribir con faster-whisper' { & .\lqtac-faster-whisper.exe --model '..\models\small' --input '..\..\prueba.wav' --output '..\..\prueba-faster.srt' --language auto --threads 8 } } finally { Pop-Location }
foreach ($srt in 'prueba-cpp.srt', 'prueba-faster.srt') {
  $text = Get-Content -LiteralPath (Join-Path $Output $srt) -Raw
  Write-Host "${srt}:`n$text"
  if ($text -notmatch 'country') { throw "$srt no contiene la transcripción esperada" }
}
Remove-Item -LiteralPath $work -Recurse -Force
Write-Host "`nListo: $Output" -ForegroundColor Green
