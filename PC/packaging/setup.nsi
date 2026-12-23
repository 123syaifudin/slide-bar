Unicode true
!define VER "0.25.1"
!include "MUI2.nsh"
Name "Slide Bar"
OutFile "Slide-Bar-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\Slide Bar"
RequestExecutionLevel user
BrandingText "XYZ Institut · www.misterx.web.id"
SetCompressor /SOLID lzma
!define MUI_ICON "icon.ico"
!define MUI_UNICON "icon.ico"
!define MUI_WELCOMEPAGE_TITLE "$(T_WTITLE)"
!define MUI_WELCOMEPAGE_TEXT "$(T_WTEXT)"
!define MUI_FINISHPAGE_LINK "$(T_LINK)"
!define MUI_FINISHPAGE_LINK_LOCATION "https://www.misterx.web.id"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Slide Bar.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(T_RUN)"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
; Bahasa mengikuti Windows. Yang pertama (English) dipakai bila bahasanya bukan keduanya.
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Indonesian"
LangString T_WTITLE ${LANG_ENGLISH} "Welcome to DeckCraft ${VER}"
LangString T_WTITLE ${LANG_INDONESIAN} "Selamat datang di DeckCraft ${VER}"
LangString T_WTEXT ${LANG_ENGLISH} "An Apple-style desktop sidebar for getting things done.$\r$\n$\r$\nMade by XYZ Institut$\r$\nwww.misterx.web.id$\r$\n$\r$\nClick Next to continue."
LangString T_WTEXT ${LANG_INDONESIAN} "Sidebar desktop bergaya Apple untuk produktivitas.$\r$\n$\r$\nDibuat oleh XYZ Institut$\r$\nwww.misterx.web.id$\r$\n$\r$\nKlik Berikutnya untuk melanjutkan."
LangString T_LINK ${LANG_ENGLISH} "Visit www.misterx.web.id"
LangString T_LINK ${LANG_INDONESIAN} "Kunjungi www.misterx.web.id"
LangString T_RUN ${LANG_ENGLISH} "Start DeckCraft now"
LangString T_RUN ${LANG_INDONESIAN} "Jalankan DeckCraft sekarang"

VIProductVersion "${VER}.0"
VIAddVersionKey /LANG=${LANG_ENGLISH} "ProductName" "Slide Bar"
VIAddVersionKey /LANG=${LANG_ENGLISH} "FileDescription" "Slide Bar Setup"
VIAddVersionKey /LANG=${LANG_ENGLISH} "FileVersion" "${VER}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "ProductVersion" "${VER}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "CompanyName" "XYZ Institut"
VIAddVersionKey /LANG=${LANG_ENGLISH} "LegalCopyright" "© 2026 XYZ Institut"
VIAddVersionKey /LANG=${LANG_INDONESIAN} "ProductName" "Slide Bar"
VIAddVersionKey /LANG=${LANG_INDONESIAN} "FileDescription" "Slide Bar Setup"
VIAddVersionKey /LANG=${LANG_INDONESIAN} "FileVersion" "${VER}"
VIAddVersionKey /LANG=${LANG_INDONESIAN} "ProductVersion" "${VER}"
VIAddVersionKey /LANG=${LANG_INDONESIAN} "CompanyName" "XYZ Institut"
VIAddVersionKey /LANG=${LANG_INDONESIAN} "LegalCopyright" "© 2026 XYZ Institut"

Section "Install"
  ; tutup Slide Bar yang sedang berjalan (saat update). Beri waktu menyimpan data dulu.
  IfSilent 0 +2
    Sleep 1500
  nsExec::Exec 'taskkill /F /IM "Slide Bar.exe"'
  Sleep 500
  SetOutPath "$INSTDIR"
  File "Slide Bar.exe"
  File "WebView2Loader.dll"
  File "icon.ico"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateDirectory "$SMPROGRAMS\Slide Bar"
  CreateShortcut "$SMPROGRAMS\Slide Bar\Slide Bar.lnk" "$INSTDIR\Slide Bar.exe" "" "$INSTDIR\icon.ico"
  CreateShortcut "$SMPROGRAMS\Slide Bar\Uninstall Slide Bar.lnk" "$INSTDIR\Uninstall.exe"
  ; Pemasangan pertama saja: pintasan desktop & jalan otomatis saat Windows menyala.
  ; Saat pembaruan otomatis (/S) pilihan pengguna tidak diubah.
  IfSilent update_done
    CreateShortcut "$DESKTOP\Slide Bar.lnk" "$INSTDIR\Slide Bar.exe" "" "$INSTDIR\icon.ico"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Slide Bar" '"$INSTDIR\Slide Bar.exe"'
  update_done:
  !define UK "Software\Microsoft\Windows\CurrentVersion\Uninstall\SlideBar"
  WriteRegStr HKCU "${UK}" "DisplayName" "Slide Bar"
  WriteRegStr HKCU "${UK}" "DisplayVersion" "${VER}"
  WriteRegStr HKCU "${UK}" "Publisher" "XYZ Institut"
  WriteRegStr HKCU "${UK}" "URLInfoAbout" "https://www.misterx.web.id"
  WriteRegStr HKCU "${UK}" "HelpLink" "https://www.misterx.web.id"
  WriteRegStr HKCU "${UK}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${UK}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UK}" "NoModify" 1
  WriteRegDWORD HKCU "${UK}" "NoRepair" 1
  ; pembaruan otomatis: buka lagi Slide Bar versi baru
  IfSilent 0 +2
    Exec '"$INSTDIR\Slide Bar.exe"'
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /F /IM "Slide Bar.exe"'
  Sleep 500
  Delete "$INSTDIR\Slide Bar.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Slide Bar\Slide Bar.lnk"
  Delete "$SMPROGRAMS\Slide Bar\Uninstall Slide Bar.lnk"
  RMDir "$SMPROGRAMS\Slide Bar"
  Delete "$DESKTOP\Slide Bar.lnk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Slide Bar"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SlideBar"
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\XYZInstitut.DeckCraft"
SectionEnd
