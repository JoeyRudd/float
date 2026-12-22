; Builds target\float-setup.exe with Inno Setup 6. See "Installer" in the README.

#define Exe "..\target\release\float.exe"

[Setup]
AppId={{D14851CB-D9AE-44B8-A3CF-5B98EF6356A5}
AppName=Float
AppVerName=Float
AppVersion={#GetStringFileInfo(Exe, "ProductVersion")}
AppPublisher=Float
; For this account only, so Windows doesn't ask for an administrator.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DefaultDirName={autopf}\Float
DisableWelcomePage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
WizardStyle=modern
WizardSizePercent=100
SetupIconFile=..\assets\float.ico
UninstallDisplayIcon={app}\float.exe
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\target
OutputBaseFilename=float-setup

[Messages]
SetupAppTitle=Float Setup
SetupWindowTitle=Float Setup
WizardSelectTasks=Install Float
SelectTasksDesc=Choose what you want, then click Install.
SelectTasksLabel2=
FinishedHeadingLabel=Float is installed
FinishedLabel=Find it in the Start menu.
ClickFinish=
RunEntryExec=Open Float

[Files]
Source: "{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\fonts\OFL.txt"; DestDir: "{app}"

[Tasks]
Name: desktop; Description: "Put an icon on the desktop"
; Later on, the switch in Float's own settings decides.
Name: startup; Description: "Start Float with Windows"; Flags: unchecked; Check: FirstTime

[Icons]
Name: "{autoprograms}\Float"; Filename: "{app}\float.exe"
Name: "{autodesktop}\Float"; Filename: "{app}\float.exe"; Tasks: desktop

[Registry]
; The same value as src\startup.rs writes. Task Manager's "disabled" mark goes too.
#define Run "Software\Microsoft\Windows\CurrentVersion"
Root: HKCU; Subkey: "{#Run}\Run"; ValueType: string; ValueName: "Float"; ValueData: """{app}\float.exe"" --tray"; Tasks: startup
Root: HKCU; Subkey: "{#Run}\Explorer\StartupApproved\Run"; ValueType: none; ValueName: "Float"; Flags: deletevalue; Tasks: startup

[Run]
Filename: "{app}\float.exe"; Description: "Open Float"; Flags: nowait postinstall skipifsilent

[Code]
const
  WM_COMMAND = $0111;
  CMD_QUIT = 199;
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

var
  First: Boolean;

function FirstTime: Boolean;
begin
  Result := First;
end;

{ Ask a running Float to quit, as its tray menu does, and wait for it. }
function QuitFloat: Boolean;
var
  Tries: Integer;
begin
  Tries := 0;
  while (FindWindowByClassName('FloatHost') <> 0) and (Tries < 30) do
  begin
    if Tries mod 10 = 0 then
      PostMessage(FindWindowByClassName('FloatHost'), WM_COMMAND, CMD_QUIT, 0);
    Sleep(100);
    Tries := Tries + 1;
  end;
  Result := FindWindowByClassName('FloatHost') = 0;
  { The window goes a moment before the program does. }
  if Tries > 0 then Sleep(300);
end;

function InitializeSetup: Boolean;
begin
  First := not RegKeyExists(HKCU,
    'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#SetupSetting("AppId")}_is1');
  Result := True;
end;

procedure InitializeWizard;
begin
  { No stock pictures. }
  WizardForm.WizardSmallBitmapImage.Visible := False;
  WizardForm.WizardBitmapImage2.Visible := False;
  WizardForm.FinishedHeadingLabel.Left := ScaleX(40);
  WizardForm.FinishedHeadingLabel.Width := WizardForm.FinishedPage.Width - ScaleX(80);
  WizardForm.FinishedLabel.Left := ScaleX(40);
  WizardForm.FinishedLabel.Width := WizardForm.FinishedHeadingLabel.Width;
  WizardForm.RunList.Left := ScaleX(40);
  WizardForm.RunList.Width := WizardForm.FinishedHeadingLabel.Width;
end;

procedure CurPageChanged(Page: Integer);
begin
  if Page = wpSelectTasks then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if QuitFloat then
    Result := ''
  else
    Result := 'Float is still running. Quit it from the tray icon, then try again.';
end;

function InitializeUninstall: Boolean;
begin
  Result := QuitFloat;
  if not Result then
    MsgBox('Float is still running. Quit it from the tray icon, then try again.', mbError, MB_OK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Command: String;
begin
  { Settings may have turned this on. Leave it if it belongs to another copy. }
  if (Step = usUninstall) and RegQueryStringValue(HKCU, RunKey, 'Float', Command) and
    (Pos(Lowercase(ExpandConstant('"{app}\float.exe"')), Lowercase(Command)) = 1) then
    RegDeleteValue(HKCU, RunKey, 'Float');
end;
