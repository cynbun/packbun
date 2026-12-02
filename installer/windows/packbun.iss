; Inno Setup script. Build it with build.ps1 next to this file, which passes
; the version from Cargo.toml. The names below must match src/brand.rs.

#define AppName "Packbun"
#define AppBin "packbun"
#define GuiExe "packbun-gui.exe"
#define CliExe "packbun.exe"
#define AppPublisher "cynbun"
#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif

[Setup]
; Same id as when it was called Deckhand, so this replaces that.
AppId={{6F1D2B57-3C4E-4E8A-9B0F-2A7C5D9E1B43}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ChangesEnvironment=yes
OutputDir=..\..\dist
OutputBaseFilename={#AppBin}-{#AppVersion}-setup
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\{#GuiExe}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Closes an open window before replacing it. The window closes on WM_CLOSE,
; and only holds back while it is writing files.
CloseApplications=yes
RestartApplications=no

[Tasks]
Name: "addtopath"; Description: "Add the command line ({#AppBin}) to PATH so it runs from any terminal"; Flags: checkedonce
Name: "desktopicon"; Description: "Desktop shortcut"; Flags: unchecked

[InstallDelete]
; From before the rename.
Type: files; Name: "{app}\deckhand.exe"
Type: filesandordirs; Name: "{userprograms}\Deckhand"

[Files]
Source: "..\..\target\release\{#GuiExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\target\release\{#CliExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#GuiExe}"
Name: "{group}\{#AppName} command line"; Filename: "{cmd}"; Parameters: "/k ""{app}\{#CliExe}"" --help"; WorkingDir: "{userdocs}"; IconFilename: "{app}\{#CliExe}"
Name: "{group}\Uninstall {#AppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#GuiExe}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: addtopath; Check: NeedsAddPath(ExpandConstant('{app}'))

[Run]
Filename: "{app}\{#GuiExe}"; Description: "Start {#AppName} now"; Flags: nowait postinstall skipifsilent

[Code]
function NeedsAddPath(Dir: string): Boolean;
var
  Path: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', Path) then
  begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Path) + ';') = 0;
end;

procedure RemoveFromPath(Dir: string);
var
  Path: string;
  P: Integer;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', Path) then
    exit;
  { Only the exact entry, not a folder that starts the same. }
  P := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Path) + ';');
  if P > 0 then
  begin
    if P > 1 then
      Delete(Path, P - 1, Length(Dir) + 1)
    else
      Delete(Path, 1, Length(Dir) + 1);
    RegWriteExpandStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', Path);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
