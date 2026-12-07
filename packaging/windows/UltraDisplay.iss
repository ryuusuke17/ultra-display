; Ultra Display Inno Setup 6 Script (x64 & ARM64)
#ifndef Arch
  #define Arch "x64"
#endif

#define AppName "Ultra Display"
#define AppVersion "0.1.0"
#define AppPublisher "Ultra Display"
#define AppExeName "ultra-desktop.exe"

#if Arch == "arm64"
  #define RustTarget "aarch64-pc-windows-msvc"
  #define ArchAllowed "arm64"
  #define Arch64Mode "arm64"
#else
  #define RustTarget "x86_64-pc-windows-msvc"
  #define ArchAllowed "x64compatible"
  #define Arch64Mode "x64compatible"
#endif

[Setup]
AppId={{9D2C4D20-3A91-4E53-91D1-F4E29A0B11A0}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\Ultra Display
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed={#ArchAllowed}
ArchitecturesInstallIn64BitMode={#Arch64Mode}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\..\windows\crates\ultra-desktop\assets\ultra.ico
UninstallDisplayIcon={app}\{#AppExeName}
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\..\dist
OutputBaseFilename=UltraDisplay-Setup-{#Arch}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "autostart"; Description: "Launch Ultra Display automatically when Windows starts"; GroupDescription: "Startup:"
Name: "firewall"; Description: "Allow Ultra Display through Windows Firewall (UDP 48789-48800, TCP 48790-48800)"; GroupDescription: "Networking:"
Name: "installvdd"; Description: "Install optional Virtual Display Driver for Extend Mode (not needed for Mirror Mode or HDMI dummy plug)"; GroupDescription: "Optional Driver:"; Flags: unchecked

[Files]
Source: "..\..\windows\target\{#RustTarget}\release\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\vdd\*"; DestDir: "{app}\vdd"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\..\docs\TESTING_GUIDE.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{group}\Install Optional Virtual Display Driver"; Filename: "{app}\vdd\install_vdd.bat"
Name: "{group}\Uninstall {#AppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "UltraDisplay"; ValueData: """{app}\{#AppExeName}"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "netsh"; Parameters: "advfirewall firewall add rule name=""Ultra Display UDP"" dir=in action=allow protocol=UDP localport=48789-48800"; Flags: runhidden; Tasks: firewall
Filename: "netsh"; Parameters: "advfirewall firewall add rule name=""Ultra Display ADB TCP"" dir=in action=allow protocol=TCP localport=48790-48800"; Flags: runhidden; Tasks: firewall
Filename: "{app}\vdd\install_vdd.bat"; Parameters: "-Quiet"; StatusMsg: "Installing optional Virtual Display Driver..."; Flags: waituntilterminated; Tasks: installvdd
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "netsh"; Parameters: "advfirewall firewall delete rule name=""Ultra Display UDP"""; Flags: runhidden
Filename: "netsh"; Parameters: "advfirewall firewall delete rule name=""Ultra Display ADB TCP"""; Flags: runhidden
