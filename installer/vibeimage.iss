; Inno Setup 6 script. Run it after a release build; it writes to target\installer.

#define Exe "..\target\release\vibeimage.exe"
#define Version GetStringFileInfo(Exe, "ProductVersion")

[Setup]
AppId={{6E1B7D0C-4B0E-4C39-9E0F-6F0B8C2B7A51}
AppName=VibeImage
AppVersion={#Version}
AppVerName=VibeImage {#Version}
AppPublisher=C1art
AppPublisherURL=https://github.com/C1art/VibeImage
DefaultDirName={autopf}\VibeImage
DisableProgramGroupPage=yes
DisableDirPage=auto
LicenseFile=..\LICENSE
; Installs for the current user, so neither installing nor updating needs an administrator.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
CloseApplications=yes
ChangesAssociations=yes
SetupIconFile=..\crates\app\assets\icons\purple.ico
UninstallDisplayIcon={app}\vibeimage.exe
UninstallDisplayName=VibeImage
OutputDir=..\target\installer
OutputBaseFilename=VibeImage-{#Version}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Tasks]
; Setup remembers tasks, so on updates this would bring back a shortcut that the user has deleted.
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked; Check: not IsUpdate
Name: associate; Description: "Offer VibeImage for opening image files"

[Files]
Source: "{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\VibeImage"; Filename: "{app}\vibeimage.exe"
Name: "{autodesktop}\VibeImage"; Filename: "{app}\vibeimage.exe"; Tasks: desktopicon

[Registry]
; Project files belong to VibeImage alone.
Root: HKA; Subkey: "Software\Classes\.vibe"; ValueType: string; ValueData: "VibeImage.Project"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\VibeImage.Project"; ValueType: string; ValueData: "VibeImage project"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\VibeImage.Project\DefaultIcon"; ValueType: string; ValueData: "{app}\vibeimage.exe,0"
Root: HKA; Subkey: "Software\Classes\VibeImage.Project\shell\open\command"; ValueType: string; ValueData: """{app}\vibeimage.exe"" ""%1"""

; Images: Windows only lets users themselves choose the default app, so this makes VibeImage
; available in "Open with" and in the settings.
Root: HKA; Tasks: associate; Subkey: "Software\Classes\VibeImage.Image"; ValueType: string; ValueData: "Image"; Flags: uninsdeletekey
Root: HKA; Tasks: associate; Subkey: "Software\Classes\VibeImage.Image\DefaultIcon"; ValueType: string; ValueData: "{app}\vibeimage.exe,0"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\VibeImage.Image\shell\open\command"; ValueType: string; ValueData: """{app}\vibeimage.exe"" ""%1"""
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage"; Flags: uninsdeletekey
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "VibeImage"
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Light, fast image viewer and editor"
Root: HKA; Tasks: associate; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "VibeImage"; ValueData: "Software\VibeImage\Capabilities"; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".png"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.png\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jpg"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.jpg\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jpeg"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.jpeg\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jpe"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.jpe\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jfif"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.jfif\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".gif"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.gif\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".webp"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.webp\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".bmp"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.bmp\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".dib"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.dib\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".tif"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.tif\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".tiff"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.tiff\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ico"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.ico\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".svg"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.svg\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".psd"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.psd\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".psb"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.psb\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".heic"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.heic\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".heif"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.heif\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".hif"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.hif\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".avif"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.avif\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".dng"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.dng\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".cr2"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.cr2\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".cr3"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.cr3\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".nef"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.nef\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".nrw"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.nrw\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".arw"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.arw\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".sr2"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.sr2\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".raf"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.raf\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".orf"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.orf\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".rw2"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.rw2\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pef"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.pef\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Tasks: associate; Subkey: "Software\VibeImage\Capabilities\FileAssociations"; ValueType: string; ValueName: ".srw"; ValueData: "VibeImage.Image"
Root: HKA; Tasks: associate; Subkey: "Software\Classes\.srw\OpenWithProgids"; ValueType: string; ValueName: "VibeImage.Image"; ValueData: ""; Flags: uninsdeletevalue

[UninstallDelete]
; Models for the editor, which the app downloads when they are first needed.
Type: filesandordirs; Name: "{localappdata}\VibeImage\models"
Type: dirifempty; Name: "{localappdata}\VibeImage"

[Run]
Filename: "{app}\vibeimage.exe"; Description: "{cm:LaunchProgram,VibeImage}"; Flags: nowait postinstall
Filename: "ms-settings:defaultapps?registeredAppUser=VibeImage"; Description: "Choose VibeImage as the default image viewer"; Tasks: associate; Flags: shellexec nowait postinstall skipifsilent unchecked

[Code]
function IsUpdate(): Boolean;
begin
  Result := RegKeyExists(HKCU, ExpandConstant(
    'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#SetupSetting("AppId")}_is1'));
end;
