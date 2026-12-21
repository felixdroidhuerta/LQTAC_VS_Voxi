# Prepara la carpeta voxi-module (la IA de Voxi) que luego empaqueta build-components.ps1.
#
# Opción A, reutilizar el módulo Qbit de Cinema Studio (llama.cpp + Qwen3-4B, ya probado):
#   build\prepare-voxi-module.ps1 -FromQbit "C:\…\Cinema Studio\qbit"
#
# Opción B, un modelo GGUF propio (por ejemplo Qwen3-1.7B, más ligero) y llama.cpp oficial:
#   build\prepare-voxi-module.ps1 -Model C:\modelos\Qwen3-1.7B-Q4_K_M.gguf [-LlamaZip llama-bXXXX-bin-win-cpu-x64.zip]
#   Sin -LlamaZip descarga la última versión CPU x64 de github.com/ggml-org/llama.cpp.
#
# Resultado: voxi-module\voxi.json, runtime\ (llama-server y DLL), models\ y licenses\.
param([string]$FromQbit, [string]$Model, [string]$LlamaZip, [int]$Context = 8192, [string]$Version = '1.0.0', [string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
if (!$OutputDirectory) { $OutputDirectory = Join-Path $projectRoot 'voxi-module' }
if (Test-Path -LiteralPath $OutputDirectory) { throw "Ya existe $OutputDirectory. Bórrala o indica otra con -OutputDirectory." }
New-Item -ItemType Directory -Path (Join-Path $OutputDirectory 'runtime'), (Join-Path $OutputDirectory 'models'), (Join-Path $OutputDirectory 'licenses') -Force | Out-Null

if ($FromQbit) {
  $qbit = Get-Content -LiteralPath (Join-Path $FromQbit 'qbit.json') -Raw | ConvertFrom-Json
  Copy-Item -Path (Join-Path $FromQbit 'runtime\*') -Destination (Join-Path $OutputDirectory 'runtime') -Recurse
  Copy-Item -LiteralPath (Join-Path $FromQbit $qbit.model) -Destination (Join-Path $OutputDirectory 'models')
  if (Test-Path -LiteralPath (Join-Path $FromQbit 'licenses')) { Copy-Item -Path (Join-Path $FromQbit 'licenses\*') -Destination (Join-Path $OutputDirectory 'licenses') -Recurse }
  $modelName = Split-Path -Leaf $qbit.model
  $engine = if ($qbit.engine) { $qbit.engine } else { 'llama.cpp + ' + $modelName }
} else {
  if (!$Model -or !(Test-Path -LiteralPath $Model)) { throw 'Indica -FromQbit o un modelo GGUF con -Model.' }
  if (!$LlamaZip) {
    $releases = Invoke-RestMethod -Uri 'https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=20' -Headers @{ 'User-Agent' = 'VS-Voxi' }
    $asset = $releases.assets | Where-Object { $_.name -match '^llama-b\d+-bin-win-cpu-x64\.zip$' } | Select-Object -First 1
    if (!$asset) { throw 'No se encuentra la versión CPU x64 de llama.cpp en GitHub.' }
    $LlamaZip = Join-Path $env:TEMP $asset.name
    Write-Host "Descargando $($asset.name)…"
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $LlamaZip
  }
  $unpacked = Join-Path $env:TEMP ('vsvoxi-llama-' + [guid]::NewGuid())
  Expand-Archive -LiteralPath $LlamaZip -DestinationPath $unpacked
  $server = Get-ChildItem -LiteralPath $unpacked -Recurse -Filter 'llama-server.exe' | Select-Object -First 1
  if (!$server) { throw 'El ZIP de llama.cpp no contiene llama-server.exe.' }
  # Solo el servidor y sus bibliotecas: el resto de ejecutables de llama.cpp no hacen falta.
  Copy-Item -LiteralPath $server.FullName -Destination (Join-Path $OutputDirectory 'runtime')
  Get-ChildItem -LiteralPath $server.DirectoryName -Filter '*.dll' | Copy-Item -Destination (Join-Path $OutputDirectory 'runtime')
  Get-ChildItem -LiteralPath $unpacked -Recurse -File | Where-Object { $_.Name -like 'LICENSE*' } | Copy-Item -Destination (Join-Path $OutputDirectory 'licenses')
  Remove-Item -LiteralPath $unpacked -Recurse -Force
  Copy-Item -LiteralPath $Model -Destination (Join-Path $OutputDirectory 'models')
  $modelName = Split-Path -Leaf $Model
  $engine = 'llama.cpp + ' + [IO.Path]::GetFileNameWithoutExtension($modelName)
  Write-Warning 'Añade a voxi-module\licenses la licencia del modelo (Qwen3: Apache 2.0) antes de publicarlo.'
}

$info = [ordered]@{ version = $Version; engine = $engine; runtime = 'runtime/llama-server.exe'; model = 'models/' + $modelName; context = $Context }
[IO.File]::WriteAllText((Join-Path $OutputDirectory 'voxi.json'), ($info | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
$ErrorActionPreference = 'Continue'; & (Join-Path $OutputDirectory 'runtime\llama-server.exe') --version 2>$null | Out-Null; $code = $LASTEXITCODE; $ErrorActionPreference = 'Stop'
if ($code -ne 0) { throw 'llama-server no arranca en esta carpeta: faltan DLL.' }
Write-Host "Módulo de Voxi listo en $OutputDirectory ($engine)." -ForegroundColor Green
Write-Host 'Para probarlo sin publicar, copia esa carpeta como "voxi" junto a VS Voxi.exe (o a la raíz del repositorio en desarrollo).'
