; Installer of the game for one Windows account, made by build.ps1. It needs no administrator.
; The game runs the next one with /UPDATE=yes, see app/src/updates.rs.

#ifndef Exe
  #error Pass the game with /DExe=<path>
#endif
#define Version GetStringFileInfo(Exe, PRODUCT_VERSION)

[Setup]
AppId=URLATE
AppName=URLATE
AppVersion={#Version}
AppVerName=URLATE {#Version}
AppPublisher=Coupyworks
AppPublisherURL=https://github.com/HyeokjinKang/URLATE-x64
AppSupportURL=https://github.com/HyeokjinKang/URLATE-x64/issues
VersionInfoVersion={#GetVersionNumbersString(Exe)}
; The game looks for this name, see `setup_name`
OutputBaseFilename=URLATE-v{#Version}-windows-x64-setup
SetupIconFile=..\app\res\urlate.ico
UninstallDisplayIcon={app}\urlate.exe
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes

MinVersion=10.0
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
; Settings and downloads are in {localappdata}\URLATE, which this leaves alone
DefaultDirName={localappdata}\Programs\URLATE
DisableProgramGroupPage=yes
; Held by the game while it runs, see `raise_other`
AppMutex=Local\URLATE

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "urlate.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\URLATE"; Filename: "{app}\urlate.exe"
Name: "{autodesktop}\URLATE"; Filename: "{app}\urlate.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\urlate.exe"; Description: "{cm:LaunchProgram,URLATE}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\urlate.exe"; Flags: nowait; Check: IsUpdate

[UninstallDelete]
; Songs and pictures can be downloaded again. Settings, records and the login stay for the next install.
Type: filesandordirs; Name: "{localappdata}\URLATE\cache"
Type: filesandordirs; Name: "{localappdata}\URLATE\update"

[Code]
const
  GameMutex = 'Local\URLATE';
  WaitStep = 100;
  WaitLimit = 20000;

function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|no}') = 'yes';
end;

{ The game that started the update still saves and closes. After the limit, AppMutex asks the player to close it. }
function InitializeSetup: Boolean;
var
  Waited: Integer;
begin
  Waited := 0;
  while IsUpdate and CheckForMutexes(GameMutex) and (Waited < WaitLimit) do
  begin
    Sleep(WaitStep);
    Waited := Waited + WaitStep;
  end;
  Result := True;
end;
