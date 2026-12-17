; Per-user installer: no admin rights, installs to %LOCALAPPDATA%\Programs\reel, adds a Start menu
; entry (found by Windows search) and a desktop icon. Built by .github/workflows/release.yml:
;   ISCC /DAppVersion=0.1.0 installer.iss
; Expects a release build WITHOUT the bundle feature: reel.exe with libmpv-2.dll and ffmpeg.exe
; next to it in target\release (build.rs copies them there).

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{2AD33ADE-5D08-409B-B9E8-85977EB8C588}
AppName=reel
AppVersion={#AppVersion}
AppPublisher=Bartis-Dev
AppPublisherURL=https://github.com/Bartis-Dev/reel
DefaultDirName={autopf}\reel
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=assets\reel.ico
UninstallDisplayIcon={app}\reel.exe
OutputDir=dist
OutputBaseFilename=reel-setup-{#AppVersion}
WizardStyle=modern
SolidCompression=yes
CloseApplications=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[CustomMessages]
en.DeleteData=Also delete reel's data (settings, favorites, markers, thumbnail cache)?
de.DeleteData=Auch die Daten von reel löschen (Einstellungen, Favoriten, Marker, Vorschaubilder)?

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "target\release\reel.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "target\release\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "target\release\ffmpeg.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\reel"; Filename: "{app}\reel.exe"
Name: "{autodesktop}\reel"; Filename: "{app}\reel.exe"; Tasks: desktopicon

[Run]
; "Open with" and Default apps entry for this reel.exe (also refreshed by every update).
Filename: "{app}\reel.exe"; Parameters: "--register"; Flags: runhidden waituntilterminated
Filename: "{app}\reel.exe"; Description: "{cm:LaunchProgram,reel}"; Flags: nowait postinstall skipifsilent
; An update started from inside reel (update.rs) runs silently with /UPDATE=1: start reel again.
Filename: "{app}\reel.exe"; Flags: nowait; Check: IsUpdate

[UninstallRun]
; Removes the "Open with" / Default apps registration made in reel's settings, if any.
Filename: "{app}\reel.exe"; Parameters: "--unregister"; RunOnceId: "unregister"; Flags: runhidden waituntilterminated

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:update|0}') = '1';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent and
     (MsgBox(CustomMessage('DeleteData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES) then
  begin
    DelTree(ExpandConstant('{userappdata}\reel'), True, True, True);
    DelTree(ExpandConstant('{localappdata}\reel'), True, True, True);
  end;
end;
