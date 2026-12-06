; Micasa 安装向导（NSIS 3）
; 构建：scripts/build-installer.sh
; 手动：makensis -INPUTCHARSET UTF8 -DAPP_EXE=/abs/path/micasa.exe installer/micasa.nsi

Unicode true
ManifestDPIAware true

!include "MUI2.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
!include "LogicLib.nsh"

!ifndef APP_EXE
  !define APP_EXE "dist/micasa.exe"
!endif
!ifndef APP_VERSION
  !define APP_VERSION "0.1.0"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "dist/MicasaSetup-${APP_VERSION}.exe"
!endif

!define APP_NAME "Micasa"
!define APP_PUBLISHER "Micasa"
!define PROGID "Micasa.Image"
!define APP_REG_KEY "SOFTWARE\Micasa"
!define APP_CAP_PATH "Micasa\Capabilities"
!define UNINST_KEY "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Micasa"

Name "${APP_NAME}"
Caption "${APP_NAME} Setup"
OutFile "${OUT_FILE}"
InstallDir "$PROGRAMFILES64\Micasa"
InstallDirRegKey HKLM "${APP_REG_KEY}" "InstallDir"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
BrandingText "${APP_NAME}"

Icon "micasa-setup.ico"
UninstallIcon "micasa-setup.ico"
!define MUI_ICON "micasa-setup.ico"
!define MUI_UNICON "micasa-setup.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEFINISHPAGE_BITMAP "welcome.bmp"

VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "FileDescription" "${APP_NAME} Setup"
VIAddVersionKey "FileVersion" "${APP_VERSION}"
VIAddVersionKey "ProductVersion" "${APP_VERSION}"
VIAddVersionKey "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey "LegalCopyright" "MIT License"
VIAddVersionKey "OriginalFilename" "MicasaSetup-${APP_VERSION}.exe"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TEXT "$(LStrFinishText)"
!define MUI_FINISHPAGE_SHOWREADME "ms-settings:defaultapps"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(LStrOpenDefaultApp)"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

; 先注册语言，后面的 LangString 和页面才能用。
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

LangString LStrSecMain        ${LANG_SIMPCHINESE} "Micasa 主程序（必需）"
LangString LStrSecMain        ${LANG_ENGLISH}     "Micasa application (required)"
LangString LStrSecMainDesc    ${LANG_SIMPCHINESE} "复制 micasa.exe 和卸载程序，创建开始菜单快捷方式。"
LangString LStrSecMainDesc    ${LANG_ENGLISH}     "Copies micasa.exe and the uninstaller, and creates Start Menu shortcuts."

LangString LStrSecDesktop     ${LANG_SIMPCHINESE} "创建桌面快捷方式"
LangString LStrSecDesktop     ${LANG_ENGLISH}     "Create a desktop shortcut"
LangString LStrSecDesktopDesc ${LANG_SIMPCHINESE} "在桌面放一个 Micasa 快捷方式。"
LangString LStrSecDesktopDesc ${LANG_ENGLISH}     "Places a Micasa shortcut on the desktop."

LangString LStrSecAssoc       ${LANG_SIMPCHINESE} "注册图片打开方式"
LangString LStrSecAssoc       ${LANG_ENGLISH}     "Register image file associations"
LangString LStrSecAssocDesc   ${LANG_SIMPCHINESE} "把 Micasa 加入常见图片格式的“打开方式”，并在 Windows“默认应用”中注册。不会强行抢默认。"
LangString LStrSecAssocDesc   ${LANG_ENGLISH}     "Adds Micasa to Open with for common image formats and registers it in Default Apps. Windows still asks before changing defaults."

LangString LStrSecHeif        ${LANG_SIMPCHINESE} "注册 HEIC / AVIF"
LangString LStrSecHeif        ${LANG_ENGLISH}     "Register HEIC / AVIF"
LangString LStrSecHeifDesc    ${LANG_SIMPCHINESE} "需要系统已安装 HEVC / AV1 解码器；没有解码器时 Micasa 会提示安装。"
LangString LStrSecHeifDesc    ${LANG_ENGLISH}     "Requires the HEVC / AV1 codecs. Micasa will show an install prompt if a codec is missing."

LangString LStrFinishText     ${LANG_SIMPCHINESE} "Micasa 已安装。$\r$\n$\r$\n双击图片即可用 Micasa 打开；如果 Windows 仍用其他程序打开，请在“默认应用”中把 Micasa 设为默认。"
LangString LStrFinishText     ${LANG_ENGLISH}     "Micasa has been installed.$\r$\n$\r$\nDouble-click an image to open it with Micasa. If Windows still uses another app, set Micasa as the default in Default Apps."

LangString LStrOpenDefaultApp ${LANG_SIMPCHINESE} "打开默认应用设置"
LangString LStrOpenDefaultApp ${LANG_ENGLISH}     "Open Default Apps settings"

LangString LStrKeepSettings   ${LANG_SIMPCHINESE} "是否保留 Micasa 的设置？$\r$\n$\r$\n选择“是”保留设置，选择“否”删除。"
LangString LStrKeepSettings   ${LANG_ENGLISH}     "Keep Micasa settings?$\r$\n$\r$\nChoose Yes to keep them, or No to delete them."

LangString LStrNeed64         ${LANG_SIMPCHINESE} "Micasa 需要 64 位 Windows。"
LangString LStrNeed64         ${LANG_ENGLISH}     "Micasa requires 64-bit Windows."
LangString LStrNeedWin10      ${LANG_SIMPCHINESE} "Micasa 需要 Windows 10 或更高版本。"
LangString LStrNeedWin10      ${LANG_ENGLISH}     "Micasa requires Windows 10 or later."
LangString LStrCloseFailed    ${LANG_SIMPCHINESE} "无法关闭正在运行的 Micasa，或安装目录不可写。请先退出 Micasa，然后重试。"
LangString LStrCloseFailed    ${LANG_ENGLISH}     "Could not close Micasa or write to the install folder. Please exit Micasa and try again."


; 每个扩展名：Open with 条目 + Applications SupportedTypes + Default Apps 映射。
!macro RegisterExt EXT
  WriteRegStr HKLM "SOFTWARE\Classes\${EXT}\OpenWithProgids" "${PROGID}" ""
  WriteRegStr HKLM "SOFTWARE\Classes\Applications\micasa.exe\SupportedTypes" "${EXT}" ""
  WriteRegStr HKLM "${APP_REG_KEY}\Capabilities\FileAssociations" "${EXT}" "${PROGID}"
!macroend

!macro UnregisterExt EXT
  DeleteRegValue HKLM "SOFTWARE\Classes\${EXT}\OpenWithProgids" "${PROGID}"
  DeleteRegValue HKLM "SOFTWARE\Classes\Applications\micasa.exe\SupportedTypes" "${EXT}"
  DeleteRegValue HKLM "${APP_REG_KEY}\Capabilities\FileAssociations" "${EXT}"
!macroend

Section "$(LStrSecMain)" SecMain
  SectionIn RO
  SetShellVarContext all
  SetRegView 64
  SetOutPath "$INSTDIR"
  SetOverwrite on

  ; 覆盖安装时先关掉正在运行的 Micasa，避免 exe 被占用。
  ExecWait '"$SYSDIR\taskkill.exe" /F /IM micasa.exe'
  Sleep 500
  ExecWait '"$SYSDIR\taskkill.exe" /F /IM micasa.exe'
  Sleep 300

  ; 确认 exe 可写；否则 File 会静默留下旧版本。
  ${If} ${FileExists} "$INSTDIR\micasa.exe"
    ClearErrors
    FileOpen $2 "$INSTDIR\micasa.exe" a
    ${If} ${Errors}
      IfSilent close_failed
      MessageBox MB_ICONSTOP "$(LStrCloseFailed)"
      close_failed:
      SetErrorLevel 2
      Quit
    ${Else}
      FileClose $2
    ${EndIf}
  ${EndIf}

  File /oname=micasa.exe "${APP_EXE}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKLM "${APP_REG_KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "${APP_REG_KEY}" "Version" "${APP_VERSION}"

  CreateDirectory "$SMPROGRAMS\Micasa"
  CreateShortCut "$SMPROGRAMS\Micasa\Micasa.lnk" "$INSTDIR\micasa.exe" "" "$INSTDIR\micasa.exe" 0 SW_SHOWNORMAL "" "Micasa image viewer"
  CreateShortCut "$SMPROGRAMS\Micasa\Uninstall Micasa.lnk" "$INSTDIR\uninstall.exe"

  WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "Micasa"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" '"$INSTDIR\micasa.exe",0'
  WriteRegStr HKLM "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegStr HKLM "${UNINST_KEY}" "Comments" "Micasa image viewer"
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "EstimatedSize" 1100

  ; ProgID 和 Applications 基础项（不依赖扩展名勾选，卸载时统一删）。
  WriteRegStr HKLM "SOFTWARE\Classes\${PROGID}" "" "Micasa Image"
  WriteRegStr HKLM "SOFTWARE\Classes\${PROGID}\DefaultIcon" "" '"$INSTDIR\micasa.exe",0'
  WriteRegStr HKLM "SOFTWARE\Classes\${PROGID}\shell\open\command" "" '"$INSTDIR\micasa.exe" "%1"'
  WriteRegStr HKLM "SOFTWARE\Classes\Applications\micasa.exe" "FriendlyAppName" "Micasa"
  WriteRegStr HKLM "SOFTWARE\Classes\Applications\micasa.exe\DefaultIcon" "" '"$INSTDIR\micasa.exe",0'
  WriteRegStr HKLM "SOFTWARE\Classes\Applications\micasa.exe\shell\open\command" "" '"$INSTDIR\micasa.exe" "%1"'
  WriteRegStr HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\micasa.exe" "" "$INSTDIR\micasa.exe"
  WriteRegStr HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\micasa.exe" "Path" "$INSTDIR"

  ; Default Apps 能力注册。
  WriteRegStr HKLM "${APP_REG_KEY}\Capabilities" "ApplicationName" "Micasa"
  WriteRegStr HKLM "${APP_REG_KEY}\Capabilities" "ApplicationDescription" "Micasa image viewer"
  WriteRegStr HKLM "${APP_REG_KEY}\Capabilities" "ApplicationIcon" '"$INSTDIR\micasa.exe",0'
  WriteRegStr HKLM "SOFTWARE\RegisteredApplications" "Micasa" "${APP_CAP_PATH}"
SectionEnd

Section "$(LStrSecDesktop)" SecDesktop
  SetShellVarContext all
  CreateShortCut "$DESKTOP\Micasa.lnk" "$INSTDIR\micasa.exe" "" "$INSTDIR\micasa.exe" 0 SW_SHOWNORMAL "" "Micasa image viewer"
SectionEnd

Section "$(LStrSecAssoc)" SecAssoc
  SetRegView 64
  !insertmacro RegisterExt ".jpg"
  !insertmacro RegisterExt ".jpeg"
  !insertmacro RegisterExt ".jpe"
  !insertmacro RegisterExt ".jfif"
  !insertmacro RegisterExt ".png"
  !insertmacro RegisterExt ".apng"
  !insertmacro RegisterExt ".gif"
  !insertmacro RegisterExt ".bmp"
  !insertmacro RegisterExt ".tif"
  !insertmacro RegisterExt ".tiff"
  !insertmacro RegisterExt ".webp"
  !insertmacro RegisterExt ".ico"
  !insertmacro RegisterExt ".svg"
  !insertmacro RegisterExt ".svgz"
  !insertmacro RegisterExt ".jxr"
  !insertmacro RegisterExt ".wdp"
  !insertmacro RegisterExt ".hdp"
  !insertmacro RegisterExt ".dds"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

Section /o "$(LStrSecHeif)" SecHeif
  SetRegView 64
  !insertmacro RegisterExt ".heic"
  !insertmacro RegisterExt ".heif"
  !insertmacro RegisterExt ".avif"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} "$(LStrSecMainDesc)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "$(LStrSecDesktopDesc)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecAssoc} "$(LStrSecAssocDesc)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecHeif} "$(LStrSecHeifDesc)"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "$(LStrNeed64)"
    Abort
  ${EndIf}
  ${IfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "$(LStrNeedWin10)"
    Abort
  ${EndIf}
  SetRegView 64
  ; 跟随系统 UI 语言：中文用简体，其他用英文，不弹语言选择框。
  System::Call 'kernel32::GetUserDefaultUILanguage() i .r0'
  IntOp $1 $0 & 0x3FF
  ${If} $1 == 4
    StrCpy $LANGUAGE 2052
  ${Else}
    StrCpy $LANGUAGE 1033
  ${EndIf}
FunctionEnd

Function un.onInit
  SetRegView 64
  System::Call 'kernel32::GetUserDefaultUILanguage() i .r0'
  IntOp $1 $0 & 0x3FF
  ${If} $1 == 4
    StrCpy $LANGUAGE 2052
  ${Else}
    StrCpy $LANGUAGE 1033
  ${EndIf}
FunctionEnd

Section "Uninstall"
  SetShellVarContext all
  SetRegView 64

  ExecWait '"$SYSDIR\taskkill.exe" /F /IM micasa.exe'
  Sleep 500
  ExecWait '"$SYSDIR\taskkill.exe" /F /IM micasa.exe'

  Delete "$SMPROGRAMS\Micasa\Micasa.lnk"
  Delete "$SMPROGRAMS\Micasa\Uninstall Micasa.lnk"
  RMDir "$SMPROGRAMS\Micasa"
  Delete "$DESKTOP\Micasa.lnk"

  !insertmacro UnregisterExt ".jpg"
  !insertmacro UnregisterExt ".jpeg"
  !insertmacro UnregisterExt ".jpe"
  !insertmacro UnregisterExt ".jfif"
  !insertmacro UnregisterExt ".png"
  !insertmacro UnregisterExt ".apng"
  !insertmacro UnregisterExt ".gif"
  !insertmacro UnregisterExt ".bmp"
  !insertmacro UnregisterExt ".tif"
  !insertmacro UnregisterExt ".tiff"
  !insertmacro UnregisterExt ".webp"
  !insertmacro UnregisterExt ".ico"
  !insertmacro UnregisterExt ".svg"
  !insertmacro UnregisterExt ".svgz"
  !insertmacro UnregisterExt ".jxr"
  !insertmacro UnregisterExt ".wdp"
  !insertmacro UnregisterExt ".hdp"
  !insertmacro UnregisterExt ".dds"
  !insertmacro UnregisterExt ".heic"
  !insertmacro UnregisterExt ".heif"
  !insertmacro UnregisterExt ".avif"

  DeleteRegKey HKLM "SOFTWARE\Classes\${PROGID}"
  DeleteRegKey HKLM "SOFTWARE\Classes\Applications\micasa.exe"
  DeleteRegValue HKLM "SOFTWARE\RegisteredApplications" "Micasa"
  DeleteRegKey HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\micasa.exe"
  DeleteRegKey HKLM "${APP_REG_KEY}"
  DeleteRegKey HKLM "${UNINST_KEY}"

  Delete "$INSTDIR\micasa.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  IfSilent keep_settings
  MessageBox MB_YESNO|MB_ICONQUESTION "$(LStrKeepSettings)" IDYES keep_settings
  RMDir /r "$APPDATA\micasa"
  keep_settings:

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd
