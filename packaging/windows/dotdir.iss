[Setup]
AppId=dev.dotdir.native
AppName=DotDir
AppVersion={#AppVersion}
DefaultDirName={autopf}\DotDir
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
DisableProgramGroupPage=yes
SetupIconFile=dotdir.ico
UninstallDisplayIcon={app}\dotdir.ico
OutputDir=..\..\dist\installers
OutputBaseFilename=DotDir-Windows-x64-Setup
SolidCompression=yes

[Files]
Source: "..\..\dist\windows\dotdir.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\windows\dotdir-typescript.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\windows\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\windows\RUST-STD-NOTICES.html"; DestDir: "{app}"; Flags: ignoreversion
Source: "dotdir.ico"; DestDir: "{app}"

[Registry]
Root: HKCU; Subkey: "Software\Classes\dotdir"; ValueType: string; ValueData: "URL:DotDir"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\dotdir"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\dotdir\shell\open\command"; ValueType: string; ValueData: """{app}\dotdir.exe"" ""%1"""

[InstallDelete]
Type: files; Name: "{autoprograms}\DotDir Native.lnk"

[Icons]
Name: "{autoprograms}\DotDir"; Filename: "{app}\dotdir.exe"; WorkingDir: "{app}"; IconFilename: "{app}\dotdir.ico"

[Run]
Filename: "{app}\dotdir.exe"; Description: "Launch DotDir"; Flags: nowait postinstall skipifsilent
