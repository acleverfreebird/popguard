; PopGuard 安装包（Inno Setup 6）
;
; 由 .github/workflows/release.yml 调用，也可本机手工编译：
;   ISCC.exe /DAppVersion=0.3.0 installer\popguard.iss
;
; 可选定义：
;   AppVersion  版本号，缺省取 0.0.0；CI 从 Cargo.toml 读取后传入
;   AppExe      待打包的 exe 路径，缺省 ..\target\release\popguard.exe
;   WithZh      定义后加入简体中文界面（依赖 Inno 自带的 Unofficial 翻译）

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef AppExe
  #define AppExe "..\target\release\popguard.exe"
#endif

#define AppName "PopGuard"
#define AppPublisher "PopGuard"
#define AppURL "https://github.com/acleverfreebird/popguard"

[Setup]
; 固定 AppId：后续版本升级会识别为同一个程序，而不是并存安装
AppId={{8B2F4C1E-6D3A-4E57-9C0B-2A7E5D4F1A93}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}/issues
AppUpdatesURL={#AppURL}/releases
; 装到当前用户目录：不需要管理员权限，写配置也不受 Program Files 的权限限制
DefaultDirName={localappdata}\Programs\PopGuard
DefaultGroupName=PopGuard
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=PopGuard-Setup-{#AppVersion}-x64
SetupIconFile=popguard.ico
UninstallDisplayIcon={app}\popguard.exe
UninstallDisplayName={#AppName} {#AppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64
ArchitecturesInstallIn64BitMode=x64
MinVersion=10.0
CloseApplications=yes
RestartApplications=no
VersionInfoVersion={#AppVersion}.0
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#AppVersion}.0
VersionInfoCompany={#AppPublisher}
VersionInfoDescription={#AppName} 安装程序
; 许可协议页：直接复用仓库根目录的 LICENSE（MIT），不另存一份副本避免两处不一致
LicenseFile=..\LICENSE

[Languages]
#ifdef WithZh
Name: "zh"; MessagesFile: "compiler:Languages\Unofficial\ChineseSimplified.isl"
#endif
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式 / Create a desktop shortcut"; GroupDescription: "附加任务 / Additional tasks:"; Flags: unchecked

[Files]
Source: "{#AppExe}"; DestDir: "{app}"; DestName: "popguard.exe"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\PopGuard"; Filename: "{app}\popguard.exe"
Name: "{group}\卸载 PopGuard / Uninstall"; Filename: "{uninstallexe}"
Name: "{autodesktop}\PopGuard"; Filename: "{app}\popguard.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\popguard.exe"; Description: "启动 PopGuard（常驻托盘）/ Launch PopGuard"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; 卸载前先结束常驻进程，否则 exe 被占用导致删除失败
Filename: "{sys}\taskkill.exe"; Parameters: "/IM popguard.exe /F"; Flags: runhidden; RunOnceId: "StopPopGuard"

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  // 覆盖安装时旧版本可能还在托盘里跑，先强制结束；未运行时 taskkill 直接失败，忽略即可
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM popguard.exe /F', '', SW_HIDE,
       ewWaitUntilTerminated, ResultCode);
  Result := '';
end;
