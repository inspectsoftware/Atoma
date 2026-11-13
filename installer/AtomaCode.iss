; AtomaCode for Windows: atomacode.exe and the bundled luau-lsp.exe, installed per user by
; default.
; Build it with scripts\build-installer.ps1, which passes the version and the release build.

#ifndef AppVersion
  #error Pass /DAppVersion=x.y.z, or build with scripts\build-installer.ps1
#endif
; The folder holding the release atomacode.exe (built with the static C runtime, so no
; Visual C++ runtime DLLs ship with it).
#ifndef Bin
  #error Pass /DBin=<folder with atomacode.exe>, or build with scripts\build-installer.ps1
#endif
; The pinned luau-lsp.exe (ADR 0012 decision 9), checked by SHA-256 in the build script, and
; the folder of third-party licence notices.
#ifndef LuauLsp
  #error Pass /DLuauLsp=<path to luau-lsp.exe>, or build with scripts\build-installer.ps1
#endif
#ifndef Notices
  #error Pass /DNotices=<installer\third-party folder>, or build with scripts\build-installer.ps1
#endif

[Setup]
AppId={{147B768C-AF25-47EE-839A-95DBCD17FF36}
AppName=AtomaCode
AppVersion={#AppVersion}
AppPublisher=inspectsoftware
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\AtomaCode
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 10: what egui's renderers and Rust's standard library need.
MinVersion=10.0
WizardStyle=modern
UninstallDisplayIcon={app}\atomacode.exe
UninstallDisplayName=AtomaCode
OutputDir=..\dist
OutputBaseFilename=AtomaCode-Setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Bin}\atomacode.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#LuauLsp}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Notices}\*.txt"; DestDir: "{app}\third-party"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\AtomaCode"; Filename: "{app}\atomacode.exe"
Name: "{autodesktop}\AtomaCode"; Filename: "{app}\atomacode.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\atomacode.exe"; Description: "{cm:LaunchProgram,AtomaCode}"; Flags: nowait postinstall skipifsilent
