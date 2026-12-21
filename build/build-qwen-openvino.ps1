# Prepara desde cero el motor Qwen3-TTS de VS Voxi con OpenVINO en CPU, sin PyTorch.
#
#   build\build-qwen-openvino.ps1 -Output <carpeta> [-Python311 <python.exe>] [-WeightFormat int8]
#
# Crea en <carpeta> la estructura que espera build-components.ps1 (-Engine <carpeta> -Only qwen):
#   app\qwen_local_generate.py                    script de VS Voxi (engine-src\qwen)
#   tools\python\Python312                        Python 3.12 (paquete NuGet oficial, sin instalador)
#   runtime\.venv_qwen                            openvino, openvino-genai, numpy y soundfile
#   runtime\models\qwen3-customvoice-openvino     voces predefinidas (serena, ryan…)
#   runtime\models\qwen3-base-openvino            clonación con muestra y transcripción
#
# La exportación a OpenVINO sí necesita PyTorch, pero en un entorno aparte con Python 3.11 que no se
# empaqueta (versiones de docs/QWEN_OPENVINO_Y_PANEL.md de LQTAC_VS_Electron).
param(
  [Parameter(Mandatory)][string]$Output,
  [string]$Python311 = 'py -3.11',
  [ValidateSet('int8', 'fp16', 'fp32')][string]$WeightFormat = 'int8',
  [string]$PythonVersion = '3.12.10'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
function Invoke-Checked([string]$what, [scriptblock]$block) { & $block; if ($LASTEXITCODE -ne 0) { throw "$what falló (código $LASTEXITCODE)" } }
New-Item -ItemType Directory -Path (Join-Path $Output 'app'), (Join-Path $Output 'tools\python'), (Join-Path $Output 'runtime\models') -Force | Out-Null
Copy-Item -LiteralPath (Join-Path $root 'engine-src\qwen\qwen_local_generate.py') -Destination (Join-Path $Output 'app') -Force

Write-Host "`n1/4 Python $PythonVersion…" -ForegroundColor Cyan
$python312 = Join-Path $Output 'tools\python\Python312'
if (!(Test-Path -LiteralPath (Join-Path $python312 'python.exe'))) {
  $nupkg = Join-Path $env:TEMP "python-$PythonVersion.zip"
  Invoke-WebRequest -Uri "https://www.nuget.org/api/v2/package/python/$PythonVersion" -OutFile $nupkg
  $tmp = Join-Path $env:TEMP ('vsvoxi-python-' + [guid]::NewGuid())
  Expand-Archive -LiteralPath $nupkg -DestinationPath $tmp
  Move-Item -LiteralPath (Join-Path $tmp 'tools') -Destination $python312
  Remove-Item -LiteralPath $tmp -Recurse -Force
}

# Runtime de Visual C++ junto a python.exe: OpenVINO lo necesita y no todos los equipos lo tienen.
foreach ($dll in 'msvcp140.dll', 'msvcp140_1.dll', 'msvcp140_2.dll', 'concrt140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
  $source = Join-Path $env:SystemRoot "System32\$dll"
  if ((Test-Path -LiteralPath $source) -and !(Test-Path -LiteralPath (Join-Path $python312 $dll))) { Copy-Item -LiteralPath $source -Destination $python312 }
}

Write-Host "`n2/4 Entorno de uso (sin PyTorch)…" -ForegroundColor Cyan
$venv = Join-Path $Output 'runtime\.venv_qwen'
$py = Join-Path $venv 'Scripts\python.exe'
if (!(Test-Path -LiteralPath $py)) { Invoke-Checked 'Crear .venv_qwen' { & (Join-Path $python312 'python.exe') -m venv $venv } }
Invoke-Checked 'Instalar OpenVINO' { & $py -m pip install --disable-pip-version-check --no-cache-dir -r (Join-Path $root 'engine-src\qwen\requirements.txt') }
Invoke-Checked 'Comprobar OpenVINO' { & $py -c "import openvino_genai, soundfile, numpy; print('OpenVINO GenAI', openvino_genai.__version__)" }
& $py -m pip uninstall -y pip setuptools 2>$null | Out-Null

Write-Host "`n3/4 Entorno de exportación (Python 3.11 + PyTorch, no se empaqueta)…" -ForegroundColor Cyan
$export = Join-Path $env:TEMP 'vsvoxi-qwen-export'
$exportPy = Join-Path $export 'Scripts\python.exe'
if (!(Test-Path -LiteralPath $exportPy)) {
  # -Python311 puede ser la ruta de python.exe o una orden como «py -3.11».
  if (Test-Path -LiteralPath $Python311) { Invoke-Checked 'Crear el entorno de exportación' { & $Python311 -m venv $export } }
  else { Invoke-Checked 'Crear el entorno de exportación' { Invoke-Expression "$Python311 -m venv `"$export`"" } }
}
Invoke-Checked 'Instalar PyTorch CPU' { & $exportPy -m pip install --disable-pip-version-check torch==2.11.0 torchaudio==2.11.0 --index-url https://download.pytorch.org/whl/cpu }
Invoke-Checked 'Instalar herramientas de exportación' { & $exportPy -m pip install --disable-pip-version-check -r (Join-Path $root 'engine-src\qwen\requirements-export.txt') --extra-index-url https://download.pytorch.org/whl/cpu }

Write-Host "`n4/4 Exportando los modelos a OpenVINO ($WeightFormat)…" -ForegroundColor Cyan
$cli = Join-Path $export 'Scripts\optimum-cli.exe'
foreach ($model in @(@{ Id = 'Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice'; Dir = 'qwen3-customvoice-openvino' }, @{ Id = 'Qwen/Qwen3-TTS-12Hz-0.6B-Base'; Dir = 'qwen3-base-openvino' })) {
  $target = Join-Path $Output "runtime\models\$($model.Dir)"
  if (!(Test-Path -LiteralPath (Join-Path $target 'openvino_talker_model.xml'))) {
    Invoke-Checked "Exportar $($model.Id)" { & $cli export openvino --model $model.Id --trust-remote-code --weight-format $WeightFormat $target }
  }
  # Licencia de Qwen3-TTS (Apache 2.0) junto a cada modelo: el componente los redistribuye.
  Invoke-WebRequest -Uri 'https://raw.githubusercontent.com/QwenLM/Qwen3-TTS/main/LICENSE' -OutFile (Join-Path $target 'LICENSE-Qwen3-TTS.txt')
  foreach ($file in 'openvino_talker_model.xml', 'openvino_talker_model.bin', 'openvino_codec_decoder.xml', 'LICENSE-Qwen3-TTS.txt') {
    $path = Join-Path $target $file
    if (!(Test-Path -LiteralPath $path) -or (Get-Item -LiteralPath $path).Length -eq 0) { throw "La exportación de $($model.Id) no está completa: falta $file" }
  }
}

Write-Host "`nPrueba de generación…" -ForegroundColor Cyan
$test = Join-Path $env:TEMP 'vsvoxi-qwen-prueba.wav'
Invoke-Checked 'Generar con la voz serena' { & $py (Join-Path $Output 'app\qwen_local_generate.py') --text 'Prueba de VS Voxi con OpenVINO.' --output $test --speaker serena --language Spanish }
Write-Host ("`nListo: {0} ({1:N1} GB)" -f $Output, ((Get-ChildItem -LiteralPath $Output -Recurse -File -Force | Measure-Object Length -Sum).Sum / 1GB)) -ForegroundColor Green
