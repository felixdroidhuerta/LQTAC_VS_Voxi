# Empaqueta los componentes opcionales de VS Voxi para una Release de GitHub (etiqueta components-v<Version>).
#
#   build\build-components.ps1 -Version 1.0.0 [-Engine ..\LQTAC_VS] [-Stt <carpeta data\stt>] [-Voxi <carpeta voxi>]
#                              [-Only qwen,melo,stt,voxi] [-HfCache <hub de Hugging Face>] [-MinAppVersion 1.0.0]
#                              [-Reuse <carpeta con components.json y partes ya publicadas>]
#
# Salida (output\components-<Version>):
#   <id>-<Version>.zip.001, .002…   cada componente en partes de 1 GB (GitHub limita cada archivo a 2 GiB)
#   components.json                 manifiesto con versión, tamaño, SHA-256, rutas y partes de cada componente
#
# Cada ZIP lleva sus archivos con la ruta final dentro de la instalación (engine\runtime\.venv_qwen, voxi\…), y
# components.json enumera esas rutas: la app solo sustituye o borra exactamente eso al instalar o desinstalar.
#
# -Reuse añade sin cambios los componentes de una publicación anterior que no estén en -Only (con su versión, para
# que la app no los ofrezca como actualización), después de comprobar el tamaño y el SHA-256 de cada parte.
param(
  [Parameter(Mandatory)][string]$Version,
  [string]$Engine,
  [string]$Stt,
  [string]$Voxi,
  [string]$HfCache = (Join-Path $env:USERPROFILE '.cache\huggingface\hub'),
  [string[]]$Only = @('qwen', 'melo', 'stt', 'voxi'),
  [string]$MinAppVersion = '2.0.0',
  [string]$OutputDirectory,
  [string]$Reuse,
  [long]$PartSize = 1GB
)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
if (!$Engine) { $Engine = Join-Path (Split-Path -Parent $projectRoot) 'LQTAC_VS' }
if (!$Stt) { $Stt = Join-Path $projectRoot 'data\stt' }
if (!$Voxi) { $Voxi = Join-Path $projectRoot 'voxi-module' }
if (!$OutputDirectory) { $OutputDirectory = Join-Path $projectRoot ('output\components-' + $Version) }
if (Test-Path -LiteralPath $OutputDirectory) { throw "La carpeta de salida ya existe: $OutputDirectory. Elige otra para no sobrescribirla." }
New-Item -ItemType Directory -Path $OutputDirectory | Out-Null

# Lista de @{ Source; Target } (Target = ruta dentro de la instalación, con /).
function Add-Entry([System.Collections.ArrayList]$list, [string]$source, [string]$target, [switch]$Optional) {
  if (!(Test-Path -LiteralPath $source)) { if ($Optional) { return } ; throw "Falta $source (necesario para $target)" }
  [void]$list.Add(@{ Source = $source; Target = $target })
}
# Modelos de Hugging Face: solo refs y snapshots (con el contenido real); blobs duplicaría el tamaño.
function Add-HfModels([System.Collections.ArrayList]$list, [string[]]$patterns) {
  if (!(Test-Path -LiteralPath $HfCache)) { Write-Warning "No hay caché de Hugging Face en ${HfCache}: los modelos se descargarán la primera vez que se usen."; return }
  foreach ($pattern in $patterns) {
    foreach ($dir in Get-ChildItem -LiteralPath $HfCache -Directory -Filter $pattern) {
      if ($list | Where-Object { $_.Target -eq "engine/runtime/hf_cache/hub/$($dir.Name)" }) { continue }
      [void]$list.Add(@{ Source = $dir.FullName; Target = "engine/runtime/hf_cache/hub/$($dir.Name)"; Hf = $true })
    }
  }
}

$definitions = [ordered]@{}
$definitions['qwen'] = {
  # Qwen3-TTS solo con OpenVINO en CPU, sin PyTorch: lo prepara build\build-qwen-openvino.ps1.
  $l = New-Object System.Collections.ArrayList
  Add-Entry $l (Join-Path $Engine 'app\qwen_local_generate.py') 'engine/app/qwen_local_generate.py'
  Add-Entry $l (Join-Path $Engine 'runtime\.venv_qwen') 'engine/runtime/.venv_qwen'
  Add-Entry $l (Join-Path $Engine 'tools\python\Python312') 'engine/tools/python/Python312'
  Add-Entry $l (Join-Path $Engine 'runtime\models\qwen3-customvoice-openvino') 'engine/runtime/models/qwen3-customvoice-openvino'
  Add-Entry $l (Join-Path $Engine 'runtime\models\qwen3-base-openvino') 'engine/runtime/models/qwen3-base-openvino'
  , $l
}
$definitions['melo'] = {
  $l = New-Object System.Collections.ArrayList
  Add-Entry $l (Join-Path $Engine 'app\melo_local_generate.py') 'engine/app/melo_local_generate.py'
  Add-Entry $l (Join-Path $Engine 'app\openvoice_local_generate.py') 'engine/app/openvoice_local_generate.py'
  Add-Entry $l (Join-Path $Engine 'runtime\.venv_melo') 'engine/runtime/.venv_melo'
  Add-Entry $l (Join-Path $Engine 'tools\python\Python311') 'engine/tools/python/Python311'
  Add-Entry $l (Join-Path $Engine 'runtime\openvoice') 'engine/runtime/openvoice'
  Add-Entry $l (Join-Path $Engine 'runtime\.nltk_data') 'engine/runtime/.nltk_data' -Optional
  Add-HfModels $l @('models--myshell-ai--*', 'models--*bert*', 'models--dccuchile--*', 'models--kykim--*', 'models--tohoku-nlp--*', 'models--cl-tohoku--*', 'models--M4869--*')
  , $l
}
$definitions['stt'] = {
  $l = New-Object System.Collections.ArrayList
  Add-Entry $l (Join-Path $Stt 'bin') 'data/stt/bin'
  Add-Entry $l (Join-Path $Stt 'faster\bin') 'data/stt/faster/bin' -Optional
  Add-Entry $l (Join-Path $Stt 'licenses') 'data/stt/licenses' -Optional
  # Modelos uno a uno: desinstalar STT no borra los modelos que el usuario haya añadido a mano.
  foreach ($file in Get-ChildItem -LiteralPath (Join-Path $Stt 'models') -File -ErrorAction SilentlyContinue) { Add-Entry $l $file.FullName "data/stt/models/$($file.Name)" }
  foreach ($dir in Get-ChildItem -LiteralPath (Join-Path $Stt 'faster\models') -Directory -ErrorAction SilentlyContinue) { Add-Entry $l $dir.FullName "data/stt/faster/models/$($dir.Name)" }
  , $l
}
$definitions['voxi'] = {
  $info = Get-Content -LiteralPath (Join-Path $Voxi 'voxi.json') -Raw | ConvertFrom-Json
  foreach ($required in @($info.runtime, $info.model)) { if (!(Test-Path -LiteralPath (Join-Path $Voxi $required))) { throw "voxi.json apunta a $required, que no existe en $Voxi" } }
  $licenses = Join-Path $Voxi 'licenses'
  if (!(Test-Path -LiteralPath $licenses) -or !(Get-ChildItem -LiteralPath $licenses -File)) { throw 'Falta voxi\licenses con las licencias de llama.cpp y del modelo.' }
  $ErrorActionPreference = 'Continue'; & (Join-Path $Voxi $info.runtime) --version 2>$null | Out-Null; $code = $LASTEXITCODE; $ErrorActionPreference = 'Stop'
  if ($code -ne 0) { throw 'llama-server no arranca; revisa que estén todas sus DLL en voxi\runtime.' }
  $l = New-Object System.Collections.ArrayList
  Add-Entry $l $Voxi 'voxi'
  , $l
}

function Get-Size([string]$path) {
  if (Test-Path -LiteralPath $path -PathType Leaf) { return (Get-Item -LiteralPath $path).Length }
  return (Get-ChildItem -LiteralPath $path -Recurse -File -Force | Measure-Object -Property Length -Sum).Sum
}

$manifest = [ordered]@{ schema = 'vs-voxi.components.v1'; version = $Version; minAppVersion = $MinAppVersion; components = @() }
if ($Reuse) {
  $previous = Get-Content -LiteralPath (Join-Path $Reuse 'components.json') -Raw | ConvertFrom-Json
  if ($previous.schema -ne $manifest.schema) { throw "El manifiesto de $Reuse no es compatible" }
  foreach ($item in $previous.components | Where-Object { $_.id -notin $Only }) {
    foreach ($part in $item.parts) {
      $path = Join-Path $Reuse $part.name
      if ((Get-Item -LiteralPath $path).Length -ne $part.size -or (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $part.sha256) { throw "$($part.name) no coincide con su manifiesto" }
      Move-Item -LiteralPath $path -Destination $OutputDirectory
    }
    $manifest.components += $item
    Write-Host "$($item.id): se reutiliza la versión $($item.version)" -ForegroundColor Green
  }
}
foreach ($id in $Only) {
  if (!$definitions.Contains($id)) { throw "Componente desconocido: $id" }
  Write-Host "== $id ==" -ForegroundColor Cyan
  $entries = & $definitions[$id]
  if (!$entries -or $entries.Count -eq 0) { Write-Warning "$id no tiene nada que empaquetar; se omite."; continue }
  $staging = Join-Path $OutputDirectory "staging-$id"
  foreach ($entry in $entries) {
    $destination = Join-Path $staging ($entry.Target -replace '/', '\')
    New-Item -ItemType Directory -Path (Split-Path -Parent $destination) -Force | Out-Null
    if (Test-Path -LiteralPath $entry.Source -PathType Leaf) { Copy-Item -LiteralPath $entry.Source -Destination $destination; continue }
    $exclude = @('__pycache__')
    if ($entry.Hf) { $exclude += 'blobs' }
    & robocopy $entry.Source $destination /E /MT:8 /R:1 /W:1 /NFL /NDL /NJH /NJS /NP /XD @exclude | Out-Null
    if ($LASTEXITCODE -gt 7) { throw "robocopy no pudo copiar $($entry.Source) (código $LASTEXITCODE)" }
  }
  $installedSize = Get-Size $staging
  $zip = Join-Path $OutputDirectory "$id-$Version.zip"
  # ZIP de .NET: admite rutas largas (entornos de Python) y archivos de más de 4 GB, y escribe las
  # rutas con «/». tar.exe de Windows fallaba con algunas carpetas de site-packages.
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  try { [IO.Compression.ZipFile]::CreateFromDirectory($staging, $zip, [IO.Compression.CompressionLevel]::Optimal, $false) }
  catch { throw "No se pudo crear el ZIP de ${id}: $($_.Exception.Message)" }
  Remove-Item -LiteralPath $staging -Recurse -Force
  $total = (Get-Item -LiteralPath $zip).Length
  $sha = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
  $parts = @(); $reader = [IO.File]::OpenRead($zip); $buffer = New-Object byte[] (8MB); $index = 0
  try {
    while ($reader.Position -lt $total) {
      $index++; $name = ('{0}-{1}.zip.{2:000}' -f $id, $Version, $index); $path = Join-Path $OutputDirectory $name
      $out = [IO.File]::Create($path); $written = 0L
      try { while ($written -lt $PartSize -and $reader.Position -lt $total) { $n = $reader.Read($buffer, 0, [int][Math]::Min($buffer.Length, $PartSize - $written)); $out.Write($buffer, 0, $n); $written += $n } } finally { $out.Dispose() }
      $parts += [ordered]@{ name = $name; size = $written; sha256 = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() }
    }
  } finally { $reader.Dispose() }
  Remove-Item -LiteralPath $zip
  $manifest.components += [ordered]@{ id = $id; version = $Version; size = $total; installedSize = $installedSize; sha256 = $sha; paths = @($entries | ForEach-Object { $_.Target }); parts = $parts }
  Write-Host ("{0}: {1:N1} GB en {2} parte(s)" -f $id, ($total / 1GB), $parts.Count) -ForegroundColor Green
}
[IO.File]::WriteAllText((Join-Path $OutputDirectory 'components.json'), ($manifest | ConvertTo-Json -Depth 6), [Text.UTF8Encoding]::new($false))
Write-Host ''
Write-Host "Listo: $OutputDirectory" -ForegroundColor Green
Write-Host 'Publícalo (con GitHub CLI) así:'
Write-Host "  gh release create components-v$Version --repo felixdroidhuerta/LQTAC_VS_Voxi --title ""Componentes $Version"" --notes ""Componentes opcionales de VS Voxi"" ""$OutputDirectory\*"""
# robocopy devuelve 1 cuando copia archivos (éxito): que no cuente como error al terminar.
exit 0
