; SPDX-License-Identifier: GPL-3.0-or-later
; Inno Setup script for SteamPlay Screen Changer.
; Build with tools\build-release.ps1 (or: ISCC.exe /DAppVersion=0.1.3 installer\setup.iss).

#ifndef AppVersion
  #define AppVersion "0.1.3"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\release\SteamPlayScreenChanger.exe"
#endif
#define AppName "SteamPlay Screen Changer"
#define AppExe "SteamPlayScreenChanger.exe"
#define AppUrl "https://github.com/Sok00/SteamPlay-Screen-Changer"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"

[Setup]
; Keep the AppId stable across versions so updates replace the old install.
AppId={{6F3C2B1E-8D4A-4E5B-9A7C-2F1D0E3B5A91}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Sok00
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}/issues
AppUpdatesURL={#AppUrl}/releases
AppCopyright=GPL-3.0-or-later
VersionInfoVersion={#AppVersion}
; Default: all users in "C:\Program Files" (asks for admin rights). The first page
; also offers "only for me", which installs to %LOCALAPPDATA%\Programs without admin.
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog commandline
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\dist
OutputBaseFilename=SteamPlay-Screen-Changer-{#AppVersion}-Setup
SetupIconFile=..\assets\generated\setup.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
WizardImageFile=..\assets\generated\wizard.bmp,..\assets\generated\wizard-125.bmp,..\assets\generated\wizard-150.bmp,..\assets\generated\wizard-200.bmp
WizardSmallImageFile=..\assets\generated\wizard-small.bmp,..\assets\generated\wizard-small-125.bmp,..\assets\generated\wizard-small-150.bmp,..\assets\generated\wizard-small-200.bmp
Compression=lzma2/max
SolidCompression=yes
; The app is closed via --quit (see below), which also restores the display.
CloseApplications=no
ShowLanguageDialog=no
LanguageDetectionMethod=uilanguage

[Languages]
; English first: it is used when the Windows language is neither German nor English.
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[CustomMessages]
en.AutostartTask=Start with Windows (in the notification area)
de.AutostartTask=Mit Windows starten (im Infobereich)
en.DesktopTask=Create a desktop shortcut
de.DesktopTask=Verknüpfung auf dem Desktop anlegen
en.LaunchApp=Start {#AppName}
de.LaunchApp={#AppName} starten
en.DeleteSettings=Also delete your settings and the log?%n%n(%1)
de.DeleteSettings=Auch deine Einstellungen und das Protokoll löschen?%n%n(%1)
en.LicensesName=Licenses
de.LicensesName=Lizenzen

[Tasks]
Name: "autostart"; Description: "{cm:AutostartTask}"; Flags: unchecked
Name: "desktopicon"; Description: "{cm:DesktopTask}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{group}\{cm:LicensesName}"; Filename: "{app}\LICENSE.txt"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Same value the app's own "Start with Windows" switch writes, so both stay in sync.
Root: HKCU; Subkey: "{#RunKey}"; ValueType: string; ValueName: "{#AppName}"; ValueData: """{app}\{#AppExe}"" --tray"; Tasks: autostart

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchApp}"; Flags: nowait postinstall skipifsilent runasoriginaluser
; Update started from the app (/SILENT ... /LAUNCH): start the new version again afterwards.
Filename: "{app}\{#AppExe}"; Flags: nowait runasoriginaluser; Check: LaunchAfterUpdate

[UninstallRun]
; Restore the display and quit a running instance before files are removed.
Filename: "{app}\{#AppExe}"; Parameters: "--quit"; Flags: runhidden waituntilterminated; RunOnceId: "QuitApp"

[Code]
const
  SettingsDir = '{userappdata}\SteamPlay Screen Changer';

{ True when the app's updater started Setup with /LAUNCH. }
function LaunchAfterUpdate: Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/LAUNCH') = 0 then
      Result := True;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Exe: String;
  Code: Integer;
begin
  Result := '';
  { Updating: ask the installed version to restore the display and exit. }
  Exe := ExpandConstant('{app}\{#AppExe}');
  if FileExists(Exe) then
    Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Dir: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    { The app may have added itself to autostart; remove that in any case. }
    RegDeleteValue(HKEY_CURRENT_USER, '{#RunKey}', '{#AppName}');
    Dir := ExpandConstant(SettingsDir);
    if DirExists(Dir) then
      if SuppressibleMsgBox(FmtMessage(CustomMessage('DeleteSettings'), [Dir]),
                            mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
        DelTree(Dir, True, True, True);
  end;
end;
