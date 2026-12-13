; Windows installer (Inno Setup 6). Built in CI:
;   iscc /DAppVersion=1.2.3 /DArch=x64 /DSourceDir=..\..\out\win-x64 UntitledReader.iss
; Installs for the current user only (no administrator rights), with a progress bar, a Start
; menu entry, an optional desktop icon and an uninstaller. Books and settings in
; %LOCALAPPDATA%\UntitledReader are kept when the app is uninstalled.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Arch
  #define Arch "x64"
#endif
#if Arch == "arm64"
  #define Allowed "arm64"
#else
  #define Allowed "x64compatible"
#endif

[Setup]
AppId={{6F0C7B1E-4E7A-4B53-9C1D-2A6E8F3B5D21}
AppName=Untitled Reader
AppVersion={#AppVersion}
AppVerName=Untitled Reader {#AppVersion}
AppPublisher=Untitled Reader contributors
AppPublisherURL=https://github.com/ubik-valis/untitled-reader
AppSupportURL=https://github.com/ubik-valis/untitled-reader/issues
DefaultDirName={autopf}\Untitled Reader
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed={#Allowed}
ArchitecturesInstallIn64BitMode={#Allowed}
MinVersion=10.0.17763
LicenseFile=..\..\LICENSE
SetupIconFile=..\..\windows\Reader\Assets\AppIcon.ico
UninstallDisplayIcon={app}\UntitledReader.exe
UninstallDisplayName=Untitled Reader
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
OutputDir=..\..\dist
OutputBaseFilename=UntitledReader-{#AppVersion}-windows-{#Arch}-setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{autoprograms}\Untitled Reader"; Filename: "{app}\UntitledReader.exe"
Name: "{autodesktop}\Untitled Reader"; Filename: "{app}\UntitledReader.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\UntitledReader.exe"; Description: "{cm:LaunchProgram,Untitled Reader}"; Flags: nowait postinstall skipifsilent
