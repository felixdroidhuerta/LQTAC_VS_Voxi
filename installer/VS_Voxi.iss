; Instalador ligero de VS Voxi 2 (Inno Setup 6.3 o superior).
; Lleva el ejecutable nativo (Tauri/Rust, con la interfaz dentro), FFmpeg y el manual. Nada de Electron, Node ni Python.
; Los componentes pesados se marcan en el asistente y los descarga la propia app al terminar
; ("VS Voxi.exe --install-components=…"), con la misma comprobación SHA-256 que Configuración → Componentes.
;
; Compilar: build\build-installer.ps1 (compila en modo release, prepara release-output\VS_Voxi y llama a ISCC).
#ifndef AppVersion
  #define AppVersion "2.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\release-output\VS_Voxi"
#endif
#define AppName "VS Voxi"
#define AppExe "VS Voxi.exe"
#define AppPublisher "LoQueTengoAquiColgado"

[Setup]
AppId={{6E0B8D52-3C1F-4B9A-9F3E-5A0D2C7B9E11}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL=https://github.com/felixdroidhuerta/LQTAC_VS_Voxi
AppSupportURL=https://github.com/felixdroidhuerta/LQTAC_VS_Voxi/issues
DefaultDirName={localappdata}\Programs\VS Voxi
DefaultGroupName=VS Voxi
DisableProgramGroupPage=yes
; Por usuario: sin administrador, y la app puede escribir sus datos y componentes junto al ejecutable.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=..\release-output
OutputBaseFilename=VS_Voxi_Setup_{#AppVersion}
SetupIconFile=..\assets\voxi-icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
WizardImageFile=wizard-large.bmp
WizardSmallImageFile=wizard-small.bmp
Compression=lzma2/ultra64
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
ShowComponentSizes=yes

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Types]
Name: "base"; Description: "Base: generación de voz, editor y conversión (lo más ligero)"
Name: "voxi"; Description: "Recomendada: base + IA de Voxi"
Name: "completa"; Description: "Completa: todo, incluidos clonación, TTS local y STT"
Name: "custom"; Description: "Personalizada"; Flags: iscustom

[Components]
Name: "core"; Description: "VS Voxi (Edge, Azure, Matxa, editor, conversión, MCP)"; Types: base voxi completa custom; Flags: fixed
Name: "voxi"; Description: "IA de Voxi · llama.cpp + Qwen3 (se descarga, ~1,3 GB)"; Types: voxi completa; ExtraDiskSpaceRequired: 1400000000
Name: "qwen"; Description: "Qwen3 TTS y clonación de voz (se descarga, ~4,5 GB)"; Types: completa; ExtraDiskSpaceRequired: 4800000000
Name: "melo"; Description: "MeloTTS y OpenVoice V2 (se descarga, ~3,5 GB)"; Types: completa; ExtraDiskSpaceRequired: 3700000000
Name: "stt"; Description: "Transcripción local: Whisper.cpp y faster-whisper (se descarga, ~1 GB)"; Types: completa; ExtraDiskSpaceRequired: 1100000000

[Tasks]
Name: "desktopicon"; Description: "Crear un acceso directo en el escritorio"; GroupDescription: "Accesos directos:"
Name: "mcpclaude"; Description: "Registrar el MCP de VS Voxi en Claude Code (si está instalado)"; GroupDescription: "Integraciones:"; Flags: unchecked

[Files]
Source: "{#SourceDir}\{#AppExe}"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "{#SourceDir}\tools\*"; DestDir: "{app}\tools"; Components: core; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#SourceDir}\docs\*"; DestDir: "{app}\docs"; Components: core; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#SourceDir}\build-info.json"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "{#SourceDir}\MicrosoftEdgeWebview2Setup.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall skipifsourcedoesntexist; Check: NeedsWebView2

[Dirs]
Name: "{app}\data"
Name: "{app}\data\projects"
Name: "{app}\data\outputs"

[Icons]
Name: "{autoprograms}\VS Voxi"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"
Name: "{autoprograms}\Desinstalar VS Voxi"; Filename: "{uninstallexe}"
Name: "{autodesktop}\VS Voxi"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
; WebView2 viene con Windows 11 y casi todos los Windows 10; si falta, se instala con el instalador oficial de Microsoft.
Filename: "{tmp}\MicrosoftEdgeWebview2Setup.exe"; Parameters: "/silent /install"; StatusMsg: "Instalando Microsoft Edge WebView2…"; Flags: waituntilterminated skipifdoesntexist; Check: NeedsWebView2
Filename: "{app}\{#AppExe}"; Parameters: "--install-components={code:SelectedDownloads}"; StatusMsg: "Descargando los componentes elegidos…"; Flags: waituntilterminated; Check: HasDownloads
Filename: "{cmd}"; Parameters: "/C claude mcp add vs-voxi --scope user -- ""{app}\{#AppExe}"" --mcp"; Flags: runhidden waituntilterminated; Tasks: mcpclaude; StatusMsg: "Registrando el MCP en Claude Code…"
Filename: "{app}\{#AppExe}"; Description: "Abrir VS Voxi"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Cierra solo los procesos que se ejecutan desde esta carpeta (app, modo MCP, motores locales y llama-server de Voxi).
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -Command ""Get-Process | Where-Object {{ $_.Path -and $_.Path.StartsWith('{app}\', 'OrdinalIgnoreCase') } | Stop-Process -Force -ErrorAction SilentlyContinue"""; Flags: runhidden waituntilterminated; RunOnceId: "StopVSVoxi"

[UninstallDelete]
; Lo que la app descargó o creó después de instalar. Los datos personales (proyectos, audios, voces) se tratan en [Code].
Type: filesandordirs; Name: "{app}\components"
Type: filesandordirs; Name: "{app}\voxi"
Type: filesandordirs; Name: "{app}\engine"
Type: filesandordirs; Name: "{app}\data\stt"
Type: filesandordirs; Name: "{app}\data\mcp"
Type: filesandordirs; Name: "{app}\data\voxi"
Type: filesandordirs; Name: "{app}\.component-*"

[Code]
var
  KeepUserData: Boolean;

function SelectedDownloads(Param: String): String;
begin
  Result := '';
  if WizardIsComponentSelected('voxi') then Result := Result + 'voxi,';
  if WizardIsComponentSelected('qwen') then Result := Result + 'qwen,';
  if WizardIsComponentSelected('melo') then Result := Result + 'melo,';
  if WizardIsComponentSelected('stt') then Result := Result + 'stt,';
  if Length(Result) > 0 then SetLength(Result, Length(Result) - 1);
end;

function HasDownloads: Boolean;
begin
  Result := SelectedDownloads('') <> '';
end;

// WebView2 Runtime registrado para el equipo o para el usuario.
function NeedsWebView2: Boolean;
var
  Version: String;
begin
  Version := '';
  if not RegQueryStringValue(HKLM, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) then
    if not RegQueryStringValue(HKLM, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) then
      RegQueryStringValue(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version);
  Result := (Version = '') or (Version = '0.0.0.0');
end;

// Al actualizar, cierra lo que corre desde la carpeta de destino para poder sustituir archivos.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  if DirExists(ExpandConstant('{app}')) then
    Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
      '-NoProfile -ExecutionPolicy Bypass -Command "Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith(''' + ExpandConstant('{app}') + '\'', ''OrdinalIgnoreCase'') } | Stop-Process -Force -ErrorAction SilentlyContinue"',
      '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  KeepUserData := True;
  if not UninstallSilent then
    KeepUserData := MsgBox('¿Quieres conservar tus proyectos, audios generados y perfiles de voz clonada?' + #13#10#13#10 +
      'Sí: se quedan en la carpeta de instalación y los recuperas si vuelves a instalar VS Voxi.' + #13#10 +
      'No: se borran junto con el programa.', mbConfirmation, MB_YESNO) = IDYES;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  App: String;
begin
  if (CurUninstallStep = usPostUninstall) and not KeepUserData then
  begin
    App := ExpandConstant('{app}');
    DelTree(App + '\data', True, True, True);
    RemoveDir(App);
  end;
end;
