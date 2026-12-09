; SPDX-License-Identifier: GPL-3.0-or-later
; Inno Setup script for Skiff (https://jrsoftware.org/isinfo.php).
; Built by scripts/build-windows.ps1, which stages files first and passes:
;   /DAppVersion=X.Y.Z /DArch=x64|arm64 /DStage=<absolute staging folder>

#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif
#ifndef Arch
  #define Arch "x64"
#endif
#ifndef Stage
  #define Stage "..\..\dist\windows-" + Arch
#endif
#define AppUrl "https://github.com/devgalib/skiff"

[Setup]
AppId={{6B7A3E52-9C1D-4F2B-8E61-2D9A4C7F1B30}
AppName=Skiff
AppVersion={#AppVersion}
AppVerName=Skiff {#AppVersion}
AppPublisher=devgalib and Skiff contributors
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}/issues
AppUpdatesURL={#AppUrl}/releases
AppCopyright=Copyright (C) 2026 devgalib and Skiff contributors
DefaultDirName={autopf}\Skiff
DefaultGroupName=Skiff
DisableProgramGroupPage=yes
LicenseFile={#Stage}\LICENSE.txt
OutputDir=..\..\dist
OutputBaseFilename=Skiff-{#AppVersion}-windows-{#Arch}-setup
SetupIconFile={#Stage}\skiff.ico
UninstallDisplayIcon={app}\skiff.exe
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
; Windows 10 and Windows 11 only.
MinVersion=10.0
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
; x64compatible also lets the x64 build install on Windows 11 on ARM (emulated).
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
PrivilegesRequired=admin
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"
Name: "firewall"; Description: "Allow Skiff through Windows Firewall on private networks (recommended)"; GroupDescription: "Network:"
Name: "firewallpublic"; Description: "Also allow on public networks (only if your home Wi-Fi is set to Public)"; GroupDescription: "Network:"; Flags: unchecked

[Files]
Source: "{#Stage}\skiff.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\skiff-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\skiff.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Skiff"; Filename: "{app}\skiff.exe"; IconFilename: "{app}\skiff.ico"
Name: "{group}\Uninstall Skiff"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Skiff"; Filename: "{app}\skiff.exe"; IconFilename: "{app}\skiff.ico"; Tasks: desktopicon

[Registry]
; Notification name and icon registered by Skiff itself; removed on uninstall.
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\io.github.devgalib.Skiff"; Flags: uninsdeletekey dontcreatekey

[Run]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""Skiff"" dir=in action=allow program=""{app}\skiff.exe"" enable=yes profile=private,domain"; Flags: runhidden; Tasks: firewall
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""Skiff CLI"" dir=in action=allow program=""{app}\skiff-cli.exe"" enable=yes profile=private,domain"; Flags: runhidden; Tasks: firewall
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""Skiff (public)"" dir=in action=allow program=""{app}\skiff.exe"" enable=yes profile=public"; Flags: runhidden; Tasks: firewallpublic
Filename: "{app}\skiff.exe"; Description: "Launch Skiff"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""Skiff"""; Flags: runhidden; RunOnceId: "fw1"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""Skiff CLI"""; Flags: runhidden; RunOnceId: "fw2"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""Skiff (public)"""; Flags: runhidden; RunOnceId: "fw3"
