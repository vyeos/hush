; Inno Setup script for Hush's Windows installer (hush-windows-x64-setup.exe).
; The release workflow compiles it with Inno Setup 6:
;
;   ISCC.exe /DAppVersion=0.1.0 /DSourceDir=<folder with hush.exe>
;            /DIconFile=<hush.ico> /DOutputDir=<folder> hush.iss
;
; It installs for the current user by default (no admin rights), into
; %LOCALAPPDATA%\Programs\Hush, and offers an all-users install instead. It
; adds a Start menu entry, Hush under "Open with" and Settings > Default apps
; for audio files, `hush` on PATH, and an uninstall entry.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\dist\hush"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

[Setup]
; Never change AppId: Windows uses it to find an installed Hush to upgrade.
AppId={{E926D5A0-A055-4AD8-8DD9-8F2311DC8B0A}
AppName=Hush
AppVersion={#AppVersion}
AppVerName=Hush {#AppVersion}
AppPublisher=vyeos
AppPublisherURL=https://github.com/vyeos/hush
AppSupportURL=https://github.com/vyeos/hush/issues
AppUpdatesURL=https://github.com/vyeos/hush/releases
DefaultDirName={autopf}\Hush
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
ChangesEnvironment=yes
CloseApplications=yes
RestartApplications=no
OutputDir={#OutputDir}
OutputBaseFilename=hush-windows-x64-setup
#ifdef IconFile
SetupIconFile={#IconFile}
#endif
UninstallDisplayIcon={app}\hush.exe
UninstallDisplayName=Hush
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes

[Tasks]
Name: desktopicon; Description: "Create a &desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: unchecked

[Files]
Source: "{#SourceDir}\hush.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Hush"; Filename: "{app}\hush.exe"
Name: "{autodesktop}\Hush"; Filename: "{app}\hush.exe"; Tasks: desktopicon

[Registry]
; One file type for everything Hush opens.
Root: HKA; Subkey: "Software\Classes\Hush.Audio"; ValueType: string; ValueData: "Audio file"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Hush.Audio\DefaultIcon"; ValueType: string; ValueData: """{app}\hush.exe"",0"
Root: HKA; Subkey: "Software\Classes\Hush.Audio\shell\open\command"; ValueType: string; ValueData: """{app}\hush.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\Applications\hush.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "Hush"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\hush.exe\shell\open\command"; ValueType: string; ValueData: """{app}\hush.exe"" ""%1"""

; Settings > Default apps.
Root: HKA; Subkey: "Software\Hush"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Hush\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Hush"
Root: HKA; Subkey: "Software\Hush\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "A minimal, fast voice recorder"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Hush"; ValueData: "Software\Hush\Capabilities"; Flags: uninsdeletevalue

; "Open with" for each extension (src/audio/decode.rs, EXTENSIONS).
Root: HKA; Subkey: "Software\Classes\.wav\OpenWithProgids"; ValueType: string; ValueName: "Hush.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Applications\hush.exe\SupportedTypes"; ValueType: string; ValueName: ".wav"; ValueData: ""
Root: HKA; Subkey: "Software\Hush\Capabilities\FileAssociations"; ValueType: string; ValueName: ".wav"; ValueData: "Hush.Audio"
Root: HKA; Subkey: "Software\Classes\.mp3\OpenWithProgids"; ValueType: string; ValueName: "Hush.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Applications\hush.exe\SupportedTypes"; ValueType: string; ValueName: ".mp3"; ValueData: ""
Root: HKA; Subkey: "Software\Hush\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mp3"; ValueData: "Hush.Audio"
Root: HKA; Subkey: "Software\Classes\.flac\OpenWithProgids"; ValueType: string; ValueName: "Hush.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Applications\hush.exe\SupportedTypes"; ValueType: string; ValueName: ".flac"; ValueData: ""
Root: HKA; Subkey: "Software\Hush\Capabilities\FileAssociations"; ValueType: string; ValueName: ".flac"; ValueData: "Hush.Audio"
Root: HKA; Subkey: "Software\Classes\.ogg\OpenWithProgids"; ValueType: string; ValueName: "Hush.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Applications\hush.exe\SupportedTypes"; ValueType: string; ValueName: ".ogg"; ValueData: ""
Root: HKA; Subkey: "Software\Hush\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ogg"; ValueData: "Hush.Audio"
Root: HKA; Subkey: "Software\Classes\.oga\OpenWithProgids"; ValueType: string; ValueName: "Hush.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Applications\hush.exe\SupportedTypes"; ValueType: string; ValueName: ".oga"; ValueData: ""
Root: HKA; Subkey: "Software\Hush\Capabilities\FileAssociations"; ValueType: string; ValueName: ".oga"; ValueData: "Hush.Audio"
Root: HKA; Subkey: "Software\Classes\.m4a\OpenWithProgids"; ValueType: string; ValueName: "Hush.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Applications\hush.exe\SupportedTypes"; ValueType: string; ValueName: ".m4a"; ValueData: ""
Root: HKA; Subkey: "Software\Hush\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m4a"; ValueData: "Hush.Audio"
Root: HKA; Subkey: "Software\Classes\.aac\OpenWithProgids"; ValueType: string; ValueName: "Hush.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Applications\hush.exe\SupportedTypes"; ValueType: string; ValueName: ".aac"; ValueData: ""
Root: HKA; Subkey: "Software\Hush\Capabilities\FileAssociations"; ValueType: string; ValueName: ".aac"; ValueData: "Hush.Audio"
; Win+R "hush".
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\hush.exe"; ValueType: string; ValueData: "{app}\hush.exe"; Flags: uninsdeletekey

; `hush` and `hush memo.wav` in any new terminal.
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Check: not IsAdminInstallMode and NeedsAddPath(ExpandConstant('{app}'))
Root: HKLM; Subkey: "SYSTEM\CurrentControlSet\Control\Session Manager\Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Check: IsAdminInstallMode and NeedsAddPath(ExpandConstant('{app}'))

[Run]
Filename: "{app}\hush.exe"; Description: "Open Hush"; Flags: nowait postinstall skipifsilent
; After an update the app started (silently, with /RELAUNCH=1), start the new version.
Filename: "{app}\hush.exe"; Flags: nowait runasoriginaluser; Check: ShouldRelaunch

[Code]
// The app passes /RELAUNCH=1 when it installs an update (src/family/update.rs).
function ShouldRelaunch: Boolean;
begin
  Result := ExpandConstant('{param:relaunch|0}') = '1';
end;

function PathKey(var Root: Integer): String;
begin
  if IsAdminInstallMode then begin
    Root := HKEY_LOCAL_MACHINE;
    Result := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';
  end else begin
    Root := HKEY_CURRENT_USER;
    Result := 'Environment';
  end;
end;

function NeedsAddPath(Dir: String): Boolean;
var
  Root: Integer;
  Key, Path: String;
begin
  Key := PathKey(Root);
  if not RegQueryStringValue(Root, Key, 'Path', Path) then begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Path) + ';') = 0;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Root: Integer;
  Key, Path, Dir: String;
  P: Integer;
begin
  if CurUninstallStep <> usPostUninstall then exit;
  Key := PathKey(Root);
  if not RegQueryStringValue(Root, Key, 'Path', Path) then exit;
  Dir := ExpandConstant('{app}');
  Path := ';' + Path + ';';
  P := Pos(';' + Uppercase(Dir) + ';', Uppercase(Path));
  if P = 0 then exit;
  Delete(Path, P, Length(Dir) + 1);
  Path := Copy(Path, 2, Length(Path) - 2);
  RegWriteExpandStringValue(Root, Key, 'Path', Path);
end;
