#define AppVersion GetEnv("JETFETCH_VERSION")
#define Source GetEnv("JETFETCH_STAGE")
[Setup]
AppId=app.jetfetch.JetFetch
AppName=JetFetch
AppVersion={#AppVersion}
AppPublisher=JetFetch
AppPublisherURL=https://ultimatevegance.github.io/jetfetch/
AppSupportURL=https://github.com/ultimatevegance/jetfetch/issues
AppUpdatesURL=https://github.com/ultimatevegance/jetfetch/releases
DefaultDirName={localappdata}\Programs\JetFetch
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=JetFetch-Windows-x64-Setup
SetupIconFile=..\assets\mark.ico
UninstallDisplayIcon={app}\JetFetch.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no
[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
[Files]
Source: "{#Source}\JetFetch.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\engines\*"; DestDir: "{app}\engines"; Flags: ignoreversion recursesubdirs createallsubdirs
[Registry]
Root: HKCU; Subkey: "Software\Classes\JetFetch.Torrent"; ValueType: string; ValueData: "BitTorrent"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\JetFetch.Torrent\shell\open\command"; ValueType: string; ValueData: """{app}\JetFetch.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\.torrent\OpenWithProgids"; ValueType: none; ValueName: "JetFetch.Torrent"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\JetFetch.Magnet"; ValueType: string; ValueData: "URL:Magnet"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\JetFetch.Magnet"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\JetFetch.Magnet\shell\open\command"; ValueType: string; ValueData: """{app}\JetFetch.exe"" ""%1"""
Root: HKCU; Subkey: "Software\JetFetch\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "JetFetch"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\JetFetch\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "JetFetch"
Root: HKCU; Subkey: "Software\JetFetch\Capabilities\URLAssociations"; ValueType: string; ValueName: "magnet"; ValueData: "JetFetch.Magnet"
Root: HKCU; Subkey: "Software\JetFetch\Capabilities\FileAssociations"; ValueType: string; ValueName: ".torrent"; ValueData: "JetFetch.Torrent"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "JetFetch"; ValueData: "Software\JetFetch\Capabilities"; Flags: uninsdeletevalue
[Icons]
Name: "{userprograms}\JetFetch"; Filename: "{app}\JetFetch.exe"
Name: "{userdesktop}\JetFetch"; Filename: "{app}\JetFetch.exe"; Tasks: desktopicon
[Run]
Filename: "{app}\JetFetch.exe"; Description: "{cm:LaunchProgram,JetFetch}"; Flags: postinstall nowait skipifsilent
