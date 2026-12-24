; Codex Studio 的 Windows x64 当前用户安装向导
Unicode true
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 32
CRCCheck force
ManifestDPIAware true
ShowInstDetails show
ShowUninstDetails show
SetOverwrite off
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"

!ifndef STAGE
 !error "请指定已核验的暂存目录 STAGE"
!endif
!ifndef OUTPUT
 !error "请指定输出文件 OUTPUT"
!endif
!ifndef VERSION
 !error "请从打包脚本传入 Studio 版本"
!endif
!ifndef FILEVERSION
 !error "请从打包脚本传入 Windows 文件版本"
!endif
Name "Codex Studio ${VERSION}"
Caption "Codex Studio 安装向导"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\Codex Studio"
BrandingText "Codex Studio  ·  Windows x64  ·  非官方项目"
VIProductVersion "${FILEVERSION}"
VIAddVersionKey "ProductName" "Codex Studio"
VIAddVersionKey "FileDescription" "Codex Studio Windows x64 安装程序"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${FILEVERSION}"
VIAddVersionKey "LegalCopyright" "Codex Studio contributors. Third-party notices included."
VIAddVersionKey "CompanyName" "qazplm1208-tech"

!define MUI_ABORTWARNING
!define MUI_ICON "${NSISDIR}\Contrib\Graphics\Icons\modern-install.ico"
!define MUI_UNICON "${NSISDIR}\Contrib\Graphics\Icons\modern-uninstall.ico"
!define MUI_WELCOMEPAGE_TITLE "安装 Codex Studio"
!define MUI_WELCOMEPAGE_TEXT "这是独立的非官方副本，使用固定的 0.177.4 引擎。$\r$\n$\r$\n安装器将联网向 OpenAI 下载最新的 x64 原包（约 820 MiB），验证签名后提取窗口和 Skydive。不需要预装 Codex，不会注册原包。$\r$\n$\r$\n安装后默认共享本机的聊天与配置，使用精简的指令模板，部分确认提示可能不同。用量统计默认保存在本机 60 天，可关闭。$\r$\n$\r$\n请预留至少 10 GB 空间。升级前请退出 Studio。升级会自动增量备份并保留上一版程序。"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "Codex Studio 已安装"
!define MUI_FINISHPAGE_TEXT "已用官方直链原包完成装配，并验证固定引擎连接。$\r$\n$\r$\n程序位置：$INSTDIR$\r$\n$\r$\n打开原版窗口，在应用中选择 Codex Studio 即可查看用量、续接任务和管理更新。"
!define MUI_FINISHPAGE_RUN "$INSTDIR\desktop\Codex Studio.exe"
!define MUI_FINISHPAGE_RUN_PARAMETERS "--official"
!define MUI_FINISHPAGE_RUN_TEXT "立即启动 Codex Studio"
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!insertmacro MUI_PAGE_FINISH
!define MUI_WELCOMEPAGE_TITLE "卸载 Codex Studio"
!define MUI_WELCOMEPAGE_TEXT "请先退出 Studio 和它的托盘程序。$\r$\n$\r$\n只移除此副本。聊天、账号、个人配置、原包缓存和本地归档都会保留。"
!insertmacro MUI_UNPAGE_WELCOME
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH
!insertmacro MUI_LANGUAGE "SimpChinese"

Var Portable
Var DesktopLink
Var Mutex

!macro LockInstaller
    System::Call 'kernel32::CreateMutexW(p0, i0, w "Local\CodexStudio-01774-Setup") p.r0 ?e'
    Pop $1
    StrCpy $Mutex $0
    ${If} $1 == 183
       MessageBox MB_OK|MB_ICONSTOP "另一个 Studio 安装或卸载进程仍在运行。" /SD IDOK
       SetErrorLevel 21
       Abort
    ${EndIf}
!macroend

Function .onInit
    !insertmacro LockInstaller
    ${IfNot} ${RunningX64}
        MessageBox MB_OK|MB_ICONSTOP "此版本仅支持 Windows x64。" /SD IDOK
        SetErrorLevel 11
        Abort
    ${EndIf}
    StrCpy $Portable 0
    StrCpy $DesktopLink 1
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/PORTABLE" $1
    ${IfNot} ${Errors}
        StrCpy $Portable 1
        StrCpy $DesktopLink 0
    ${EndIf}
    ClearErrors
    ${GetOptions} $0 "/NODESKTOP" $1
    ${IfNot} ${Errors}
        StrCpy $DesktopLink 0
    ${EndIf}
    ClearErrors
FunctionEnd

Function un.onInit
    !insertmacro LockInstaller
    StrCpy $Portable 0
    StrCpy $DesktopLink 0
FunctionEnd

!macro RunHelper OPERATION
    ClearErrors
    ExecWait '"$PLUGINSDIR\SetupHost.exe" ${OPERATION} "$INSTDIR" "$Portable" "$DesktopLink"' $0
    ${If} ${Errors}
        StrCpy $0 20
    ${EndIf}
    ReadINIStr $1 "$PLUGINSDIR\setup-result.ini" "Result" "Text"
    ${If} $1 == ""
        StrCpy $1 "无法执行安装检查。请确认已安装 .NET Framework 4.8。"
    ${EndIf}
    DetailPrint "$1"
    ${If} $0 != 0
        MessageBox MB_OK|MB_ICONSTOP "$1$\r$\n$\r$\n错误代码：$0" /SD IDOK
        SetErrorLevel $0
        Abort
    ${EndIf}
!macroend

Section "Codex Studio"
    InitPluginsDir
    SetOutPath "$PLUGINSDIR"
    File "${STAGE}\SetupHost.exe"
    File "${STAGE}\payload.json"
    DetailPrint "正在验证安装目录和可用空间…"
    !insertmacro RunHelper check
    WriteUninstaller "$PLUGINSDIR\Uninstall.exe"
    DetailPrint "正在解压 Studio 与固定的 0.177.4 运行时…"
    SetDetailsPrint textonly
    SetOutPath "$PLUGINSDIR\payload"
    File /r "${STAGE}\payload\*"
    SetOutPath "$PLUGINSDIR"
    SetDetailsPrint both
    DetailPrint "正在获取并验证官方原包、检查连接和创建升级前备份。首次下载约 820 MiB，请稍候…"
    !insertmacro RunHelper install
    SetErrorLevel 0
SectionEnd

Section "Uninstall"
    InitPluginsDir
    SetOutPath "$PLUGINSDIR"
    File "${STAGE}\SetupHost.exe"
    DetailPrint "正在检查安装清单并移除 Studio，保留聊天与个人数据…"
    !insertmacro RunHelper remove
    SetErrorLevel 0
SectionEnd
