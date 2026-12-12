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
ChangesAssociations=yes
OutputDir=..\..\dist\installers
OutputBaseFilename=DotDir-Windows-x64-Setup
SolidCompression=yes

[Files]
Source: "..\..\dist\windows\dotdir.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\windows\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\windows\RUST-STD-NOTICES.html"; DestDir: "{app}"; Flags: ignoreversion
Source: "dotdir.ico"; DestDir: "{app}"

[InstallDelete]
Type: files; Name: "{app}\providers\iso\dotdir-iso.exe"
Type: files; Name: "{app}\providers\iso\extension.yaml"
Type: dirifempty; Name: "{app}\providers\iso"
Type: files; Name: "{app}\providers\dmg\dotdir-dmg.exe"
Type: files; Name: "{app}\providers\dmg\extension.yaml"
Type: dirifempty; Name: "{app}\providers\dmg"
Type: dirifempty; Name: "{app}\providers"

Type: files; Name: "{app}\vscode-adapter\adapter.mjs"
Type: files; Name: "{app}\vscode-adapter\extension.yaml"
Type: dirifempty; Name: "{app}\vscode-adapter"

[Registry]
Root: HKCU; Subkey: "Software\Classes\.dotdirext\OpenWithProgids"; ValueType: none; ValueName: "DotDir.ExtensionPackage"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.dotdirext"; ValueType: string; ValueData: "DotDir.ExtensionPackage"; Flags: createvalueifdoesntexist uninsclearvalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Classes\DotDir.ExtensionPackage"; ValueType: string; ValueData: "DotDir Extension Package"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\DotDir.ExtensionPackage\DefaultIcon"; ValueType: string; ValueData: """{app}\dotdir.ico"",0"
Root: HKCU; Subkey: "Software\Classes\DotDir.ExtensionPackage\shell\open\command"; ValueType: string; ValueData: """{app}\dotdir.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\dotdir"; ValueType: string; ValueData: "URL:DotDir"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\dotdir"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\dotdir\shell\open\command"; ValueType: string; ValueData: """{app}\dotdir.exe"" ""%1"""

[InstallDelete]
Type: files; Name: "{app}\dotdir-typescript.exe"
Type: files; Name: "{autoprograms}\DotDir Native.lnk"

[Icons]
Name: "{autoprograms}\DotDir"; Filename: "{app}\dotdir.exe"; WorkingDir: "{app}"; IconFilename: "{app}\dotdir.ico"

[Run]
Filename: "{app}\dotdir.exe"; Description: "Launch DotDir"; Flags: nowait postinstall skipifsilent
