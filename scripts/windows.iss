#ifndef BuildProfile
  #define BuildProfile "release"
#endif
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId=dev.iyazerski.piron
AppName=Piron
AppVersion={#AppVersion}
VersionInfoVersion={#AppVersion}
AppPublisher=Piron
DefaultDirName={localappdata}\Programs\Piron
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SourceDir=..
OutputDir=target
OutputBaseFilename=Piron-Setup
SetupIconFile=assets\windows\Piron.ico
UninstallDisplayIcon={app}\Piron.exe
CloseApplications=yes
RestartApplications=no

[Files]
Source: "target\{#BuildProfile}\piron.exe"; DestDir: "{app}"; DestName: "Piron.exe"
Source: "LICENSE"; DestDir: "{app}"
Source: "THIRD_PARTY_LICENSES.md"; DestDir: "{app}"
Source: "target\wsl\piron-engine-linux-*.tar.gz"; DestDir: "{app}\wsl"

[Icons]
Name: "{autoprograms}\Piron"; Filename: "{app}\Piron.exe"

[Run]
Filename: "{app}\Piron.exe"; Description: "Open Piron"; Flags: nowait postinstall skipifsilent
Filename: "{app}\Piron.exe"; Flags: nowait skipifnotsilent; Check: IsUpdate

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;
