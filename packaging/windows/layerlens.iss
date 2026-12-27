; Inno Setup 6 script, run by build.sh. Installs for the current user without admin rights; the dialog at
; the start offers an install for all users.
#ifndef AppVersion
  #error Pass /DAppVersion, /DBaseVersion, /DSource and /DOutput (see build.sh).
#endif

[Setup]
AppId={{7E2B6C1A-3F0D-4E8B-9C57-1D4A8B2E6F31}
AppName=LayerLens
AppVersion={#AppVersion}
AppPublisher=Huntler
AppPublisherURL=https://github.com/Huntler/LayerLens
VersionInfoVersion={#BaseVersion}
DefaultDirName={autopf}\LayerLens
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
SetupIconFile={#Source}\layerlens.ico
UninstallDisplayIcon={app}\layerlens.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
OutputDir={#Output}
OutputBaseFilename=LayerLens-{#AppVersion}-windows-x86_64-setup

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; Flags: unchecked

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\LayerLens"; Filename: "{app}\layerlens-gui.exe"; IconFilename: "{app}\layerlens.ico"
Name: "{autodesktop}\LayerLens"; Filename: "{app}\layerlens-gui.exe"; IconFilename: "{app}\layerlens.ico"; Tasks: desktopicon

[Registry]
; .lens is LayerLens's own format. .gcode and .3mf only get LayerLens in "Open with": the default stays.
Root: HKA; Subkey: "Software\Classes\.lens"; ValueType: string; ValueData: "LayerLens.Scene"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Classes\.lens\OpenWithProgids"; ValueType: string; ValueName: "LayerLens.Scene"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Classes\.gcode\OpenWithProgids"; ValueType: string; ValueName: "LayerLens.Gcode"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Classes\.3mf\OpenWithProgids"; ValueType: string; ValueName: "LayerLens.3mf"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty

Root: HKA; Subkey: "Software\Classes\LayerLens.Scene"; ValueType: string; ValueData: "LayerLens scene"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\LayerLens.Scene\DefaultIcon"; ValueType: string; ValueData: "{app}\layerlens.ico"
Root: HKA; Subkey: "Software\Classes\LayerLens.Scene\shell\open\command"; ValueType: string; ValueData: """{app}\layerlens-gui.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\LayerLens.Gcode"; ValueType: string; ValueData: "G-code"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\LayerLens.Gcode\DefaultIcon"; ValueType: string; ValueData: "{app}\layerlens.ico"
Root: HKA; Subkey: "Software\Classes\LayerLens.Gcode\shell\open\command"; ValueType: string; ValueData: """{app}\layerlens-gui.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\LayerLens.3mf"; ValueType: string; ValueData: "Sliced 3MF project"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\LayerLens.3mf\shell\open\command"; ValueType: string; ValueData: """{app}\layerlens-gui.exe"" ""%1"""

[Run]
Filename: "{app}\layerlens-gui.exe"; Description: "Start LayerLens"; Flags: nowait postinstall skipifsilent
