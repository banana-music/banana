; Banana's Windows installer. package.ps1 builds the files and calls this. See docs/windows-installer.md.
#if !Defined(Version) || !Defined(Program)
  #error Run tools/windows/package.ps1. It passes the version, the program's name and the folders.
#endif
; 0.1.0 installed the program as banana.exe. Discord's list of games has "banana/banana.exe" for another app, so in the
; folder Banana it showed that game whenever Banana's own status was empty. This setup replaces the file and moves the
; shortcuts and the startup entry that pointed at it.
#define OldProgram "banana.exe"
#ifndef AppName
  #define AppName "Banana"
#endif
; Never change this key: it is how a newer installer finds the older version.
#define AppKey "BananaMusic." + AppName
#define Docs "https://github.com/banana-music/banana/blob/main/"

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
UninstallDisplayIcon={app}\{#Program}
UninstallDisplayName={#AppName}
OutputBaseFilename={#AppName}-Setup-{#Version}
; Light or dark, as Windows is set.
WizardStyle=modern dynamic
WizardSmallImageFile=..\..\assets\brand\installer\setup-corner.png
WizardSmallImageFileDynamicDark=..\..\assets\brand\installer\setup-corner.png
WizardImageFile=..\..\assets\brand\installer\setup-side.png
WizardImageFileDynamicDark=..\..\assets\brand\installer\setup-side.png
; Looks back 64 MB for repeats instead of 8. Setup needs that much memory more while it unpacks. The packing itself needs
; most of a gigabyte, so it runs in a 64-bit process of its own.
Compression=lzma2/ultra64
LZMAUseSeparateProcess=yes
SolidCompression=yes
; Banana may sit in the tray. Windows asks it to end, as at sign-out, and it takes the Apple helper with it. The old name
; is here because [InstallDelete] removes that file, which counts as an update.
CloseApplications=force
CloseApplicationsFilter={#Program},{#OldProgram}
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
Type: files; Name: "{app}\{#OldProgram}"

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#Bootstrapper}"; DestName: "WebView2Setup.exe"; Flags: dontcopy

[Icons]
Name: "{userprograms}\{#AppName}"; Filename: "{app}\{#Program}"
Name: "{userdesktop}\{#AppName}"; Filename: "{app}\{#Program}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#Program}"; Description: "Open {#AppName}"; Flags: postinstall nowait skipifsilent

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  RuntimeKey = 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  InstalledKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#AppKey}_is1';
  // Banana with Listen together writes it at every start, so Windows opens banana-music:// links with it.
  LinkKey = 'Software\Classes\banana-music';

// An older Banana may not understand what a newer one saved, so it only goes over it when the listener says so. A silent
// setup can't ask: it changes nothing and ends with exit code 1.
function InitializeSetup: Boolean;
var
  Installed: String;
  Ours, Theirs: Int64;
begin
  Result := True;
  if not RegQueryStringValue(HKCU, InstalledKey, 'DisplayVersion', Installed) then Exit;
  if not StrToVersion(Installed, Theirs) or not StrToVersion('{#Version}', Ours) then Exit;
  if ComparePackedVersion(Ours, Theirs) >= 0 then Exit;
  Log('Version ' + Installed + ' is installed, and this setup has the older {#Version}.');
  // Yes comes first, so Enter keeps the newer version.
  Result := not WizardSilent and (TaskDialogMsgBox('You already have {#AppName} ' + Installed,
    'This setup would replace it with {#Version}, which is older. The older version may not read everything the newer one saved.',
    mbConfirmation, MB_YESNO, ['&Keep ' + Installed, '&Install {#Version} anyway'], 0) = IDNO);
end;

type
  // The first fields of Windows' LITEM. It reads no further than the mask asks.
  TLinkItem = record
    Mask: Cardinal;
    Link: Integer;
    State: Cardinal;
    StateMask: Cardinal;
  end;

function SetLinkItem(Window: HWND; Message: Cardinal; Unused: Longint; var Item: TLinkItem): Longint;
  external 'SendMessageW@user32.dll stdcall';

procedure OpenDocument(Sender: TObject; const Link: String; LinkType: TSysLinkType);
var
  Code: Integer;
begin
  ShellExec('open', Link, '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

// TERMS.md says that installing Banana means agreeing to it, so the page with the Install button links it.
procedure InitializeWizard;
var
  Terms: TNewLinkLabel;
  Item: TLinkItem;
begin
  Terms := TNewLinkLabel.Create(WizardForm);
  Terms.Parent := WizardForm.ReadyPage;
  Terms.Caption := 'By installing Banana, you agree to the <a href="{#Docs}TERMS.md">Terms of Service</a>. '
    + 'See also the <a href="{#Docs}PRIVACY.md">Privacy Policy</a>.';
  Terms.OnLinkClick := @OpenDocument;
  Terms.Left := WizardForm.ReadyMemo.Left;
  Terms.Width := WizardForm.ReadyMemo.Width;
  Terms.AdjustHeight;
  Terms.Top := WizardForm.ReadyMemo.Top + WizardForm.ReadyMemo.Height - Terms.Height;
  Terms.Anchors := [akLeft, akRight, akBottom];
  WizardForm.ReadyMemo.Height := WizardForm.ReadyMemo.Height - Terms.Height - ScaleY(8);
  if not IsDarkInstallMode then Exit;
  // Windows' blue is too dim on the dark page, so both links take the text's colour and keep their line.
  Item.Mask := 3; // LIF_ITEMINDEX or LIF_STATE
  Item.State := $10; // LIS_DEFAULTCOLORS
  Item.StateMask := $10;
  for Item.Link := 0 to 1 do SetLinkItem(Terms.Handle, $702, 0, Item); // LM_SETITEM
end;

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

// Ends each running copy of one program in this folder.
procedure EndCopies(Service: Variant; const Name: String);
var
  Found: Variant;
  Path: String;
  I: Integer;
begin
  Path := ExpandConstant('{app}\') + Name;
  StringChangeEx(Path, '\', '\\', True);
  StringChangeEx(Path, '''', '\''', True);
  Found := Service.ExecQuery('SELECT * FROM Win32_Process WHERE ExecutablePath = ''' + Path + '''');
  for I := 0 to Found.Count - 1 do
  try
    Found.ItemIndex(I).Terminate();
  except
    // It ended by itself in the meantime.
  end;
end;

// Windows keeps a program's file until its last process is really gone, which is later than it leaves the process list.
function InUse(const Name: String): Boolean;
var
  Path: String;
begin
  Result := False;
  Path := ExpandConstant('{app}\') + Name;
  if not FileExists(Path) then Exit;
  try
    TFileStream.Create(Path, fmOpenReadWrite or fmShareExclusive).Free;
  except
    Result := True;
  end;
end;

// Setup closes a running Banana by itself, the uninstaller does not. Ends only the copy in this folder, with its Apple helper,
// and waits up to 15 seconds for both.
procedure StopInstalledCopy;
var
  Locator, Service: Variant;
  Tries: Integer;
begin
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\cimv2');
    for Tries := 1 to 30 do
    begin
      EndCopies(Service, '{#Program}');
      EndCopies(Service, 'apple-player\BananaMusicPlayer.exe');
      if not InUse('{#Program}') and not InUse('apple-player\BananaMusicPlayer.exe') then Exit;
      Sleep(500);
    end;
    Log('A running copy did not end in time.');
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
    and (CompareText(Trim(Command), '"' + ExpandConstant('{app}\{#Program}') + '"') = 0) then
    RegDeleteValue(HKCU, RunKey, '{#AppName}');
end;

// Windows would hand banana-music:// links to a program that is gone. A key that another Banana wrote stays, since
// that one opens them now. Banana writes the command in this form.
procedure RemoveLinkScheme;
var
  Command: String;
begin
  if RegQueryStringValue(HKCU, LinkKey + '\shell\open\command', '', Command)
    and (CompareText(Trim(Command), '"' + ExpandConstant('{app}\{#Program}') + '" "%1"') = 0) then
  begin
    if RegDeleteKeyIncludingSubkeys(HKCU, LinkKey) then Log('Removed the banana-music link entry.')
    else Log('Could not remove the banana-music link entry.');
  end;
end;

// An older version's "Open Banana when Windows starts" opens the old file. Banana writes the entry in this form.
procedure MoveStartupEntry;
var
  Command: String;
begin
  if RegQueryStringValue(HKCU, RunKey, '{#AppName}', Command)
    and (CompareText(Trim(Command), '"' + ExpandConstant('{app}\{#OldProgram}') + '"') = 0) then
  begin
    RegWriteStringValue(HKCU, RunKey, '{#AppName}', '"' + ExpandConstant('{app}\{#Program}') + '"');
    Log('Moved the startup entry to {#Program}.');
  end;
end;

// Setup makes its own shortcuts again. These are the ones it did not make: a taskbar or Start pin, or a shortcut the
// listener put on the desktop. Only those that open the old file in this folder change.
procedure MoveShortcutsIn(Shell: Variant; const Folder: String);
var
  Found: TFindRec;
  Link: Variant;
  OldPath, NewPath, Icon: String;
begin
  OldPath := ExpandConstant('{app}\{#OldProgram}');
  NewPath := ExpandConstant('{app}\{#Program}');
  if not FindFirst(AddBackslash(Folder) + '*.lnk', Found) then Exit;
  try
    repeat
      try
        Link := Shell.CreateShortcut(AddBackslash(Folder) + Found.Name);
        if CompareText(Link.TargetPath, OldPath) = 0 then
        begin
          Link.TargetPath := NewPath;
          Icon := Link.IconLocation;
          if CompareText(Copy(Icon, 1, Length(OldPath)), OldPath) = 0 then
            Link.IconLocation := NewPath + Copy(Icon, Length(OldPath) + 1, Length(Icon));
          Link.Save();
          Log('Moved the shortcut ' + AddBackslash(Folder) + Found.Name + ' to {#Program}.');
        end;
      except
        Log('Could not read the shortcut ' + Found.Name + ': ' + GetExceptionMessage);
      end;
    until not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

procedure MoveShortcuts;
var
  Shell: Variant;
  Pinned: String;
begin
  try
    Shell := CreateOleObject('WScript.Shell');
  except
    Log('Could not move the shortcuts: ' + GetExceptionMessage);
    Exit;
  end;
  Pinned := ExpandConstant('{userappdata}\Microsoft\Internet Explorer\Quick Launch\User Pinned\');
  MoveShortcutsIn(Shell, Pinned + 'TaskBar');
  MoveShortcutsIn(Shell, Pinned + 'StartMenu');
  MoveShortcutsIn(Shell, ExpandConstant('{userdesktop}'));
  MoveShortcutsIn(Shell, ExpandConstant('{userprograms}'));
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep <> ssPostInstall then Exit;
  MoveStartupEntry;
  MoveShortcuts;
end;

// Banana's Update button runs this setup with /BananaRestart=1 and has already closed itself. Banana starts again when the
// setup ends: in the new version after an install, in the old one when the setup stopped or rolled back.
// {app} isn't known yet when the setup stopped early, so the fixed folder from [Setup] is used.
procedure DeinitializeSetup;
var
  Code: Integer;
  Folder: String;
begin
  if ExpandConstant('{param:BananaRestart|0}') <> '1' then Exit;
  Folder := ExpandConstant('{localappdata}\Programs\{#AppName}');
  if not FileExists(Folder + '\{#Program}') then Exit;
  Exec(Folder + '\{#Program}', '', Folder, SW_SHOWNORMAL, ewNoWait, Code);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep <> usUninstall then Exit;
  StopInstalledCopy;
  RemoveStartupEntry;
  RemoveLinkScheme;
end;
