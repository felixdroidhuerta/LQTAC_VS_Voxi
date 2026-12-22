# Prepara desde cero el motor MeloTTS y OpenVoice V2 de VS Voxi (PyTorch en CPU).
#
#   build\build-melo.ps1 -Output <carpeta>
#
# Crea en <carpeta> la estructura que espera build-components.ps1 (-Engine <carpeta> -Only melo):
#   app\melo_local_generate.py, app\openvoice_local_generate.py   scripts de VS Voxi (engine-src\melo)
#   tools\python\Python311               Python 3.11 (paquete NuGet oficial, sin instalador)
#   runtime\.venv_melo                   PyTorch CPU, MeloTTS y OpenVoice, con versiones fijas
#   runtime\openvoice\checkpoints_v2     modelos de OpenVoice V2; runtime\openvoice\licenses, las licencias
#   runtime\.nltk_data                   recursos de pronunciación de NLTK
#   runtime\hf_cache                     modelos de los seis idiomas y WavMark (engine-src\melo\modelos.json)
#
# Al final genera una voz por idioma y una clonación con la caché en modo sin conexión.
param(
  [Parameter(Mandatory)][string]$Output,
  [string]$PythonVersion = '3.11.9',
  [string]$MeloCommit = '209145371cff8fc3bd60d7be902ea69cbdb7965a',
  [string]$OpenVoiceCommit = '74a1d147b17a8c3092dd5430504bd83ef6c7eb23',
  [string]$NltkCommit = '550b6625bcef1f2abff2ff770a5a0d272c9c6b2a'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$source = Join-Path $root 'engine-src\melo'
$runtime = Join-Path $Output 'runtime'
# OpenVoice lee su README al instalarse: sin UTF-8 falla con la codificación de Windows.
$env:PYTHONUTF8 = '1'
function Invoke-Checked([string]$what, [scriptblock]$block) { & $block; if ($LASTEXITCODE -ne 0) { throw "$what falló (código $LASTEXITCODE)" } }
function Get-Checked([string]$url, [string]$path, [string]$sha256) {
  New-Item -ItemType Directory -Path (Split-Path -Parent $path) -Force | Out-Null
  Invoke-WebRequest -Uri $url -OutFile $path -MaximumRetryCount 3 -RetryIntervalSec 10
  if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $sha256) { throw "El SHA-256 de $url no coincide" }
}
New-Item -ItemType Directory -Path (Join-Path $Output 'app'), (Join-Path $Output 'tools\python'), $runtime -Force | Out-Null
Copy-Item -LiteralPath (Join-Path $source 'melo_local_generate.py'), (Join-Path $source 'openvoice_local_generate.py') -Destination (Join-Path $Output 'app') -Force

Write-Host "`n1/4 Python $PythonVersion…" -ForegroundColor Cyan
$python311 = Join-Path $Output 'tools\python\Python311'
if (!(Test-Path -LiteralPath (Join-Path $python311 'python.exe'))) {
  $tmp = Join-Path ([IO.Path]::GetTempPath()) ('vsvoxi-python-' + [guid]::NewGuid())
  Invoke-WebRequest -Uri "https://www.nuget.org/api/v2/package/python/$PythonVersion" -OutFile "$tmp.zip" -MaximumRetryCount 3 -RetryIntervalSec 10
  Expand-Archive -LiteralPath "$tmp.zip" -DestinationPath $tmp
  Copy-Item -LiteralPath (Join-Path $tmp 'tools') -Destination $python311 -Recurse
  Remove-Item -LiteralPath $tmp, "$tmp.zip" -Recurse -Force
}
# Runtime de Visual C++ junto a python.exe: PyTorch lo necesita y no todos los equipos lo tienen.
foreach ($dll in 'msvcp140.dll', 'msvcp140_1.dll', 'msvcp140_2.dll', 'concrt140.dll', 'vcomp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
  $system = Join-Path $env:SystemRoot "System32\$dll"
  if ((Test-Path -LiteralPath $system) -and !(Test-Path -LiteralPath (Join-Path $python311 $dll))) { Copy-Item -LiteralPath $system -Destination $python311 }
}

Write-Host "`n2/4 Entorno con PyTorch, MeloTTS y OpenVoice…" -ForegroundColor Cyan
$venv = Join-Path $runtime '.venv_melo'
$py = Join-Path $venv 'Scripts\python.exe'
if (!(Test-Path -LiteralPath $py)) { Invoke-Checked 'Crear .venv_melo' { & (Join-Path $python311 'python.exe') -m venv $venv } }
$pip = '-m', 'pip', 'install', '--disable-pip-version-check', '--no-cache-dir', '--no-deps'
Invoke-Checked 'Instalar las dependencias' { & $py @pip -r (Join-Path $source 'requirements.txt') }
Invoke-Checked 'Instalar MeloTTS y OpenVoice' { & $py @pip "https://github.com/myshell-ai/MeloTTS/archive/$MeloCommit.zip" "https://github.com/myshell-ai/OpenVoice/archive/$OpenVoiceCommit.zip" }
$site = Join-Path $venv 'Lib\site-packages'
Invoke-Checked 'Instalar el analizador coreano' { & $py @pip --target (Join-Path $site 'mecab_ko_vendor') -r (Join-Path $source 'requirements-coreano.txt') }
Copy-Item -LiteralPath (Join-Path $source 'eunjeon.py') -Destination $site
# setuptools se queda: librosa 0.9.1 usa pkg_resources.
Invoke-Checked 'Quitar pip' { & $py -m pip uninstall -y pip }
# Cabeceras y bibliotecas para compilar extensiones de PyTorch: no hacen falta para usarlo.
Remove-Item -LiteralPath (Join-Path $site 'torch\include') -Recurse -Force -ErrorAction SilentlyContinue
Get-ChildItem -LiteralPath (Join-Path $site 'torch\lib') -Filter '*.lib' | Remove-Item -Force

Write-Host "`n3/4 Modelos…" -ForegroundColor Cyan
$nltk = "https://raw.githubusercontent.com/nltk/nltk_data/$NltkCommit/packages"
Get-Checked "$nltk/corpora/cmudict.zip" (Join-Path $runtime '.nltk_data\corpora\cmudict.zip') 'd07cca47fd72ad32ea9d8ad1219f85301eeaf4568f8b6b73747506a71fb5afd6'
Get-Checked "$nltk/taggers/averaged_perceptron_tagger.zip" (Join-Path $runtime '.nltk_data\taggers\averaged_perceptron_tagger.zip') 'e1f13cf2532daadfd6f3bc481a49859f0b8ea6432ccdcd83e6a49a5f19008de9'
Get-Checked "$nltk/taggers/averaged_perceptron_tagger_eng.zip" (Join-Path $runtime '.nltk_data\taggers\averaged_perceptron_tagger_eng.zip') '6025f530624335c67d6547d44757b357b4e79bae030a0383e9887a92c1718f0b'
Invoke-Checked 'Descargar los modelos' { & $py (Join-Path $source 'preparar_modelos.py') $runtime }
$licenses = Join-Path $runtime 'openvoice\licenses'
Invoke-WebRequest -Uri "https://raw.githubusercontent.com/myshell-ai/MeloTTS/$MeloCommit/LICENSE" -OutFile (Join-Path $licenses 'LICENSE-MeloTTS.txt')
Invoke-WebRequest -Uri "https://raw.githubusercontent.com/myshell-ai/OpenVoice/$OpenVoiceCommit/LICENSE" -OutFile (Join-Path $licenses 'LICENSE-OpenVoice.txt')

Write-Host "`n4/4 Pruebas…" -ForegroundColor Cyan
$env:HF_HOME = Join-Path $runtime 'hf_cache'
$env:HF_HUB_CACHE = Join-Path $env:HF_HOME 'hub'
$env:PYTHONDONTWRITEBYTECODE = '1'
$tests = Join-Path $Output 'pruebas'
New-Item -ItemType Directory -Path $tests -Force | Out-Null
$samples = @(
  @{ Id = 'ES'; Language = 'Español'; Text = 'Hola, soy Voxi. Esta es una prueba de la voz local en español.' },
  @{ Id = 'EN'; Language = 'English'; Text = 'Hello, this is a test of the local voice.' },
  @{ Id = 'FR'; Language = 'Français'; Text = 'Bonjour, ceci est un essai de la voix locale.' },
  @{ Id = 'ZH'; Language = '中文'; Text = '你好，这是本地语音测试。' },
  @{ Id = 'JP'; Language = '日本語'; Text = 'こんにちは、これはテストです。' },
  @{ Id = 'KR'; Language = '한국어'; Text = '안녕하세요. 테스트입니다.' }
)
foreach ($sample in $samples) {
  $wav = Join-Path $tests "$($sample.Id).wav"
  Invoke-Checked "Generar en $($sample.Language)" { & $py (Join-Path $Output 'app\melo_local_generate.py') --text $sample.Text --language $sample.Language --speaker $sample.Id --output $wav }
  if ((Get-Item -LiteralPath $wav).Length -lt 40000) { throw "La voz de prueba en $($sample.Language) está vacía o es demasiado corta" }
}
$clone = Join-Path $tests 'clon.wav'
Invoke-Checked 'Clonar con OpenVoice' { & $py (Join-Path $Output 'app\openvoice_local_generate.py') --text 'Esta es una voz clonada de prueba.' --language es --ref-audio (Join-Path $tests 'ES.wav') --checkpoints (Join-Path $runtime 'openvoice\checkpoints_v2') --output $clone }
if ((Get-Item -LiteralPath $clone).Length -lt 40000) { throw 'La clonación de prueba está vacía o es demasiado corta' }
Write-Host ("`nListo: {0} ({1:N1} GB)" -f $Output, ((Get-ChildItem -LiteralPath $Output -Recurse -File -Force | Measure-Object Length -Sum).Sum / 1GB)) -ForegroundColor Green
