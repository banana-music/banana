; Banana's Windows installer. package.ps1 builds the files and calls this. See docs/windows-installer.md.
#ifndef Version
  #error Run tools/windows/package.ps1. It passes the version and the folders.
#endif
#ifndef AppName
  #define AppName "Banana"
#endif
; Never change this key: it is how a newer installer finds the older version.
#define AppKey "BananaMusic." + AppName

[Setup]
AppId={#AppKey}
AppName={#AppName}
AppVersion={#Version}
AppVerName={#AppName} {#Version}
AppPublisher=Banana Music
AppPublisherURL=https://github.com/banana-music/banana
VersionInfoVersion={#Version}
; Beside, never inside, the folder %LOCALAPPDATA%\Banana that holds what the listener made.
DefaultDirName={localappdata}\Programs\{#AppName}
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
MinVersion=10.0.17763
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\..\assets\brand\app-icons\windows\icon-yellow.ico
UninstallDisplayIcon={app}\banana.exe
UninstallDisplayName={#AppName}
OutputBaseFilename={#AppName}-Setup-{#Version}
; Light or dark, as Windows is set.
WizardStyle=modern dynamic
WizardSmallImageFile=..\..\assets\brand\installer\setup-corner.png
WizardSmallImageFileDynamicDark=..\..\assets\brand\installer\setup-corner.png
WizardImageFile=..\..\assets\brand\installer\setup-side.png
WizardImageFileDynamicDark=..\..\assets\brand\installer\setup-side.png
Compression=lzma2
SolidCompression=yes
; Banana may sit in the tray. Windows asks it to end, as at sign-out, and it takes the Apple helper with it.
CloseApplications=force
CloseApplicationsFilter=banana.exe
RestartApplications=no
#ifdef Sign
SignTool=banana
SignedUninstaller=yes
#endif

[Messages]
ConfirmUninstall=Remove %1 from this PC?%n%nYour saved Banana data and sign-ins stay on this PC. Banana's privacy policy lists how to delete them.

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[InstallDelete]
; Banana refuses a helper folder with a file it does not know, so nothing of an older version may stay.
Type: filesandordirs; Name: "{app}\apple-player"

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#Bootstrapper}"; DestName: "WebView2Setup.exe"; Flags: dontcopy

[Icons]
Name: "{userprograms}\{#AppName}"; Filename: "{app}\banana.exe"
Name: "{userdesktop}\{#AppName}"; Filename: "{app}\banana.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\banana.exe"; Description: "Open {#AppName}"; Flags: postinstall nowait skipifsilent

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  RuntimeKey = 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';

function RuntimeIn(Root: Integer): Boolean;
var
  Found: String;
begin
  Result := RegQueryStringValue(Root, RuntimeKey, 'pv', Found) and (Found <> '') and (Found <> '0.0.0.0');
end;

function HasRuntime: Boolean;
begin
  Result := RuntimeIn(HKLM32) or RuntimeIn(HKCU);
end;

// Banana's window needs Microsoft's WebView2 runtime. Without administrator rights Microsoft's setup installs it for this user.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  if HasRuntime then Exit;
  ExtractTemporaryFile('WebView2Setup.exe');
  Exec(ExpandConstant('{tmp}\WebView2Setup.exe'), '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, Code);
  if not HasRuntime then
    Result := 'Banana needs the Microsoft Edge WebView2 Runtime, and Microsoft''s installer could not add it. Check your internet connection and try again.';
end;

// Setup closes a running Banana by itself, the uninstaller does not. Ends only the copy in this folder.
procedure StopInstalledCopy;
var
  Locator, Service, Found, Copy: Variant;
  Path: String;
  I: Integer;
begin
  Path := ExpandConstant('{app}\banana.exe');
  StringChangeEx(Path, '\', '\\', True);
  StringChangeEx(Path, '''', '\''', True);
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\cimv2');
    Found := Service.ExecQuery('SELECT * FROM Win32_Process WHERE ExecutablePath = ''' + Path + '''');
    for I := 0 to Found.Count - 1 do
    begin
      Copy := Found.ItemIndex(I);
      Copy.Terminate();
    end;
    if Found.Count > 0 then Sleep(1500);
  except
    Log('Could not check for a running copy: ' + GetExceptionMessage);
  end;
end;

// "Open Banana when Windows starts" would point at a program that is gone. Another copy's entry stays.
procedure RemoveStartupEntry;
var
  Command: String;
begin
  if RegQueryStringValue(HKCU, RunKey, '{#AppName}', Command)
    and (CompareText(Trim(Command), '"' + ExpandConstant('{app}\banana.exe') + '"') = 0) then
    RegDeleteValue(HKCU, RunKey, '{#AppName}');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep <> usUninstall then Exit;
  StopInstalledCopy;
  RemoveStartupEntry;
end;
