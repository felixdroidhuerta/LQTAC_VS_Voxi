# Mide en este equipo cuánto tarda la IA de Voxi instalada (llama.cpp + Qwen3 1,7B) con las 24 frases del panel de eficiencia.
# Arranca su propia copia del motor con los mismos parámetros que VS Voxi, no ejecuta ninguna acción y la cierra al acabar.
#   powershell -NoProfile -ExecutionPolicy Bypass -File medir-tiempos.ps1 [-Voxi "C:\...\VS Voxi\voxi"] [-Salida tiempos.json]
param([string]$Voxi = (Join-Path "$env:LOCALAPPDATA" 'Programs\VS Voxi\voxi'), [string]$Salida = (Join-Path ([IO.Path]::GetTempPath()) 'voxi-tiempos.json'))
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$datos = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'peticiones.json')) | ConvertFrom-Json
$info = [IO.File]::ReadAllText((Join-Path $Voxi 'voxi.json')) | ConvertFrom-Json
$motor = Join-Path $Voxi $info.runtime; $modelo = Join-Path $Voxi $info.model
$escucha = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $escucha.Start(); $puerto = $escucha.LocalEndpoint.Port; $escucha.Stop()
# Igual que voxi.rs: un hilo menos que los procesadores lógicos, entre 2 y 8.
$hilos = [Math]::Min(8, [Math]::Max(2, [Environment]::ProcessorCount - 1))
$equipo = [ordered]@{ hilos = $hilos; logicos = [Environment]::ProcessorCount }
if ($env:OS -eq 'Windows_NT') {
  $so = Get-CimInstance Win32_OperatingSystem
  $equipo.procesador = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name.Trim()
  $equipo.ram_gb = [Math]::Round($so.TotalVisibleMemorySize / 1MB, 1); $equipo.ram_libre_gb = [Math]::Round($so.FreePhysicalMemory / 1MB, 1)
  $equipo.vsvoxi_abierto = [bool](Get-Process -Name 'VS Voxi', 'vs-voxi' -ErrorAction SilentlyContinue); $equipo.otra_ia_cargada = [bool](Get-Process -Name 'llama-server' -ErrorAction SilentlyContinue)
}
function Pedir($mensaje, $maximo) {
  $cuerpo = @{ messages = @(@{ role = 'system'; content = $datos.instrucciones }, @{ role = 'user'; content = $mensaje }); tools = $datos.herramientas; tool_choice = 'auto'; temperature = 0.3; max_tokens = $maximo; cache_prompt = $true; chat_template_kwargs = @{ enable_thinking = $false } } | ConvertTo-Json -Depth 30 -Compress
  $reloj = [Diagnostics.Stopwatch]::StartNew()
  $r = Invoke-RestMethod -Uri "http://127.0.0.1:$puerto/v1/chat/completions" -Method Post -ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes($cuerpo)) -TimeoutSec 600
  [pscustomobject]@{ s = [Math]::Round($reloj.Elapsed.TotalSeconds, 1); r = $r }
}
$opciones = @{ FilePath = $motor; WorkingDirectory = (Split-Path $motor); PassThru = $true; ArgumentList = @('-m', "`"$modelo`"", '--host', '127.0.0.1', '--port', $puerto, '-c', $info.context, '-np', '1', '-t', $hilos, '--jinja', '--no-webui') }
if ($env:OS -eq 'Windows_NT') { $opciones.WindowStyle = 'Hidden' }
$reloj = [Diagnostics.Stopwatch]::StartNew()
$proceso = Start-Process @opciones
try {
  while ($true) {
    if ($proceso.HasExited) { throw 'El motor de Voxi se cerró al arrancar.' }
    if ($reloj.Elapsed.TotalSeconds -gt 180) { throw 'El motor de Voxi no respondió en 3 minutos.' }
    try { if ((Invoke-RestMethod "http://127.0.0.1:$puerto/health" -TimeoutSec 3).status -eq 'ok') { break } } catch { }
    Start-Sleep -Milliseconds 300
  }
  $equipo.arranque_s = [Math]::Round($reloj.Elapsed.TotalSeconds, 1)
  $equipo.primera_lectura_s = (Pedir 'hola' 1).s
  Write-Host ($equipo | ConvertTo-Json -Compress)
  $filas = foreach ($f in $datos.frases) {
    $p = Pedir $f.mensaje 700; $t = $p.r.timings; $llamada = $p.r.choices[0].message.tool_calls
    $fila = [pscustomobject]@{ frase = $f.frase; s = $p.s; tokens = $t.predicted_n; tokens_por_s = [Math]::Round($t.predicted_per_second, 1); hizo = $(if ($llamada) { "$($llamada[0].function.name) $($llamada[0].function.arguments)" } else { "$($p.r.choices[0].message.content)" }) }
    Write-Host "$($fila.s) s · $($fila.tokens_por_s) tokens/s · $($fila.frase)"; $fila
  }
  $proceso.Refresh(); $equipo.memoria_motor_gb = [Math]::Round($proceso.WorkingSet64 / 1GB, 2)
  $equipo.media_s = [Math]::Round(($filas | Measure-Object s -Average).Average, 1)
  [IO.File]::WriteAllText($Salida, ([ordered]@{ equipo = $equipo; frases = @($filas) } | ConvertTo-Json -Depth 6), [Text.UTF8Encoding]::new($false))
  Write-Host "Media: $($equipo.media_s) s por frase. Resultado en $Salida"
} finally { if (!$proceso.HasExited) { Stop-Process -Id $proceso.Id } }
