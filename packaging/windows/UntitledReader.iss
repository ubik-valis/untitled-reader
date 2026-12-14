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
; An update installed from the app with "Restart Now" (/relaunch=1) opens the app again.
Filename: "{app}\UntitledReader.exe"; Flags: nowait; Check: Relaunch

[CustomMessages]
en.NoWebView2=Untitled Reader shows book pages with Microsoft Edge WebView2, which is not installed on this computer (Windows 11 includes it).%n%nAfter setup, install it from Microsoft's website, then open Untitled Reader.%n%nOpen Microsoft's WebView2 page now?
de.NoWebView2=Untitled Reader zeigt Buchseiten mit Microsoft Edge WebView2 an, das auf diesem Computer nicht installiert ist (Windows 11 enthält es).%n%nInstallieren Sie es nach dem Setup von der Microsoft-Website und öffnen Sie dann Untitled Reader.%n%nDie WebView2-Seite von Microsoft jetzt öffnen?

[Code]
function Relaunch: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:relaunch|0}') = '1');
end;

// WebView2 registers itself here (Microsoft's documented check: a version other than empty or 0.0.0.0).
function HasWebView2Key(Root: Integer; Key: String): Boolean;
var Version: String;
begin
  Result := RegQueryStringValue(Root, Key, 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0');
end;

function HasWebView2: Boolean;
var Id: String;
begin
  Id := '\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  Result := HasWebView2Key(HKLM, 'SOFTWARE\WOW6432Node' + Id) or HasWebView2Key(HKLM, 'SOFTWARE' + Id)
    or HasWebView2Key(HKCU, 'Software' + Id);
end;

// Setup goes on either way; it only says what is missing. Nothing is downloaded by setup itself.
procedure CurStepChanged(CurStep: TSetupStep);
var Code: Integer;
begin
  if (CurStep = ssPostInstall) and not HasWebView2 then
    if SuppressibleMsgBox(CustomMessage('NoWebView2'), mbInformation, MB_YESNO, IDNO) = IDYES then
      ShellExec('open', 'https://developer.microsoft.com/microsoft-edge/webview2/', '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;
