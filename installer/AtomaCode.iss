; AtomaCode for Windows: atomacode.exe, the bundled luau-lsp.exe and the terminal's console
; host, installed per user by default.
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
; Microsoft's conpty.dll and OpenConsole.exe (ADR 0013, amended), pinned in
; installer\conpty.txt: the terminal's console host, loaded from beside atomacode.exe.
#ifndef Console
  #error Pass /DConsole=<folder with conpty.dll and OpenConsole.exe>, or build with scripts\build-installer.ps1
#endif

[Setup]
AppId={{147B768C-AF25-47EE-839A-95DBCD17FF36}
AppName=Atoma Code
AppVersion={#AppVersion}
AppPublisher=inspectsoftware
AppPublisherURL=https://github.com/inspectsoftware/Atoma
AppSupportURL=https://github.com/inspectsoftware/Atoma
AppUpdatesURL=https://github.com/inspectsoftware/Atoma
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
; The chrome mark. atomacode.exe carries no icon resource, so the shortcuts and the
; uninstall entry point at the .ico installed beside it.
SetupIconFile=..\ide\atomacode\assets\mark.ico
UninstallDisplayIcon={app}\atomacode.ico
UninstallDisplayName=Atoma Code
OutputDir=..\dist
OutputBaseFilename=AtomaCode-Setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Bin}\atomacode.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#LuauLsp}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Console}\conpty.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Console}\OpenConsole.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Notices}\*.txt"; DestDir: "{app}\third-party"; Flags: ignoreversion
Source: "..\ide\atomacode\assets\mark.ico"; DestDir: "{app}"; DestName: "atomacode.ico"; Flags: ignoreversion

[InstallDelete]
; An install from before the name got its space left shortcuts named "AtomaCode".
Type: files; Name: "{autoprograms}\AtomaCode.lnk"
Type: files; Name: "{autodesktop}\AtomaCode.lnk"

[Icons]
Name: "{autoprograms}\Atoma Code"; Filename: "{app}\atomacode.exe"; IconFilename: "{app}\atomacode.ico"; AppUserModelID: "Atoma.AtomaCode"
Name: "{autodesktop}\Atoma Code"; Filename: "{app}\atomacode.exe"; IconFilename: "{app}\atomacode.ico"; Tasks: desktopicon; AppUserModelID: "Atoma.AtomaCode"

[Run]
Filename: "{app}\atomacode.exe"; Description: "{cm:LaunchProgram,Atoma Code}"; Flags: nowait postinstall skipifsilent

[Code]
// ADR 0014: Source control uses the user's own git. Without it on PATH, say so once after
// installing; never block (a silent install with /SUPPRESSMSGBOXES just continues).
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and (FileSearch('git.exe', GetEnv('PATH')) = '') then
    SuppressibleMsgBox('Atoma Code is installed. Its Source control view needs Git 2.25 or later, ' +
      'which wasn''t found on PATH. Everything else works without it.' + #13#10#13#10 +
      'To use Source control, install Git from git-scm.com, then restart Atoma Code.',
      mbInformation, MB_OK, IDOK);
end;
