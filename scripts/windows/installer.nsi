; AI小镇 Windows 安装程序：把组装好的应用文件夹（AI小镇.exe + WebView2Loader.dll + resources\）
; 打成 setup.exe。应用文件夹由打包流程准备好（见 scripts/windows/build.mjs 的 assemble，
; Windows 本机打包按同样布局：exe 改名 AI小镇.exe，程序和数据进 resources\）。
;
; 用法（路径一律给绝对路径，且不含中文，避免命令行编码问题）：
;   makensis /DAPP_VERSION=0.5.0 /DSRCDIR=E:\...\target\winpkg\app /DOUTFILE=E:\...\ai-town-0.5.0-windows-x64-setup.exe [/DAPPICON=E:\...\app.ico] scripts\windows\installer.nsi
;
; 没有代码签名：别的电脑第一次打开时 SmartScreen 会拦一下，点「更多信息 → 仍要运行」。

!include "MUI2.nsh"
!include "nsDialogs.nsh"
!include "LogicLib.nsh"

!ifndef APP_VERSION
!error "用 /DAPP_VERSION=<版本> 传入 package.json 的版本号"
!endif
!ifndef SRCDIR
!error "用 /DSRCDIR=<应用文件夹绝对路径> 传入组装好的 AI小镇 文件夹"
!endif
!ifndef OUTFILE
!error "用 /DOUTFILE=<输出路径> 传入 setup.exe 的完整输出路径"
!endif

!define APP_NAME "AI小镇"
!define EXE_NAME "AI小镇.exe"
!define UNINST_NAME "Uninstall AI小镇.exe"
!define REG_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"
!define PUBLISHER "mewamew and contributors"

Name "${APP_NAME}"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\${APP_NAME}"
RequestExecutionLevel admin
SetCompressor /SOLID lzma

VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "FileDescription" "${APP_NAME}"
VIAddVersionKey "ProductVersion" "${APP_VERSION}"
VIAddVersionKey "FileVersion" "${APP_VERSION}"
VIAddVersionKey "LegalCopyright" "Copyright 2026 ${PUBLISHER}"
VIAddVersionKey "Comments" "https://github.com/mewamew/my_ai_town"

!ifdef APPICON
!define MUI_ICON "${APPICON}"
!define MUI_UNICON "${APPICON}"
!endif

!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE_NAME}"
!define MUI_FINISHPAGE_RUN_TEXT "运行 ${APP_NAME}"

!insertmacro MUI_PAGE_LICENSE "${SRCDIR}\resources\app\licenses\LICENSE"
!insertmacro MUI_PAGE_DIRECTORY

Var hDesktopCheck

; 桌面快捷方式勾选页
Page custom DesktopPage
Function DesktopPage
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}
  ${NSD_CreateCheckbox} 0 8u 100% 12u "创建桌面快捷方式（${APP_NAME}）"
  Pop $hDesktopCheck
  ${NSD_SetState} $hDesktopCheck ${BST_CHECKED}
  nsDialogs::Show
FunctionEnd

!insertmacro MUI_PAGE_INSTFILES

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; 中文界面（语言文件在 NSIS 的 Contrib\Language files 下）
!insertmacro MUI_LANGUAGE "SimpChinese"

Section "${APP_NAME}" SecMain
  SetOutPath "$INSTDIR"
  File /r "${SRCDIR}\*.*"

  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${EXE_NAME}" "" "$INSTDIR\${EXE_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\卸载 ${APP_NAME}.lnk" "$INSTDIR\${UNINST_NAME}"

  ${NSD_GetState} $hDesktopCheck $0
  ${If} $0 == ${BST_CHECKED}
    CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${EXE_NAME}" "" "$INSTDIR\${EXE_NAME}"
  ${EndIf}

  WriteUninstaller "$INSTDIR\${UNINST_NAME}"

  WriteRegStr HKLM "${REG_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKLM "${REG_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKLM "${REG_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${REG_KEY}" "DisplayIcon" "$INSTDIR\${EXE_NAME}"
  WriteRegStr HKLM "${REG_KEY}" "UninstallString" '"$INSTDIR\${UNINST_NAME}"'
  WriteRegStr HKLM "${REG_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKLM "${REG_KEY}" "URLInfoAbout" "https://github.com/mewamew/my_ai_town"
  WriteRegDWORD HKLM "${REG_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${REG_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\${UNINST_NAME}"
  Delete "$SMPROGRAMS\${APP_NAME}\*.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"
  IfFileExists "$DESKTOP\${APP_NAME}.lnk" 0 +2
    Delete "$DESKTOP\${APP_NAME}.lnk"
  ; 运行数据在用户数据目录（AI_TOWN_HOME 或平台惯例位置），不在安装目录里，直接删安装目录
  RMDir /r "$INSTDIR"
  DeleteRegKey HKLM "${REG_KEY}"
SectionEnd