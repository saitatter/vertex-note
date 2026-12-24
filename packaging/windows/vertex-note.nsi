; SPDX-License-Identifier: AGPL-3.0-or-later
; Installer for the current user, which needs no administrator. Expects VERSION, BINARY, and OUTPUT.

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include MUI2.nsh
!include x64.nsh

!define NAME "VertexNote Preview"
!define ID "VertexNotePreview"
!define PROGRAM "vertex-note.exe"
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\${ID}"
!define SETTINGS "Software\${ID}"

Name "${NAME}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\${NAME}"
InstallDirRegKey HKCU "${SETTINGS}" "InstallDir"

!define MUI_ICON "${__FILEDIR__}\vertex-note.ico"
!define MUI_UNICON "${__FILEDIR__}\vertex-note.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${PROGRAM}"
!insertmacro MUI_PAGE_LICENSE "${__FILEDIR__}\..\..\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Romanian"

!define SHCNE_ASSOCCHANGED 0x08000000

!macro RefreshAssociations
	System::Call 'shell32::SHChangeNotify(i ${SHCNE_ASSOCCHANGED}, i 0, p 0, p 0)'
!macroend

; The file is offered to be opened with this program, without taking it away from another one.
!macro Offer EXTENSION TYPE DESCRIPTION
	WriteRegStr HKCU "Software\Classes\${ID}.${TYPE}" "" "${DESCRIPTION}"
	WriteRegStr HKCU "Software\Classes\${ID}.${TYPE}\DefaultIcon" "" '"$INSTDIR\${PROGRAM}",0'
	WriteRegStr HKCU "Software\Classes\${ID}.${TYPE}\shell\open\command" "" '"$INSTDIR\${PROGRAM}" "%1"'
	WriteRegStr HKCU "Software\Classes\${EXTENSION}\OpenWithProgIds" "${ID}.${TYPE}" ""
!macroend

!macro Withdraw EXTENSION TYPE
	DeleteRegKey HKCU "Software\Classes\${ID}.${TYPE}"
	DeleteRegValue HKCU "Software\Classes\${EXTENSION}\OpenWithProgIds" "${ID}.${TYPE}"
	ReadRegStr $0 HKCU "Software\Classes\${EXTENSION}" ""
	${If} $0 == "${ID}.${TYPE}"
		DeleteRegValue HKCU "Software\Classes\${EXTENSION}" ""
	${EndIf}
	; Only if nobody else uses them.
	DeleteRegKey /ifempty HKCU "Software\Classes\${EXTENSION}\OpenWithProgIds"
	DeleteRegKey /ifempty HKCU "Software\Classes\${EXTENSION}"
!macroend

Function .onInit
	${IfNot} ${RunningX64}
		MessageBox MB_OK|MB_ICONSTOP "${NAME} needs a 64-bit version of Windows." /SD IDOK
		Abort
	${EndIf}
FunctionEnd

Section "${NAME}" SectionProgram
	SectionIn RO
	SetOutPath "$INSTDIR"
	; A program that is running cannot be replaced.
	ClearErrors
	File "/oname=${PROGRAM}" "${BINARY}"
	${If} ${Errors}
		MessageBox MB_OK|MB_ICONSTOP "Close ${NAME} and try again." /SD IDOK
		SetErrorLevel 2
		Quit
	${EndIf}
	File "${__FILEDIR__}\..\..\LICENSE"
	WriteUninstaller "$INSTDIR\uninstall.exe"

	WriteRegStr HKCU "${SETTINGS}" "InstallDir" "$INSTDIR"
	!insertmacro Offer ".xopp" "Document" "VertexNote document"
	!insertmacro Offer ".pdf" "Pdf" "PDF document"

	WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "${NAME}"
	WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
	WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\${PROGRAM}"
	WriteRegStr HKCU "${UNINSTALL}" "Publisher" "The VertexNote Team"
	WriteRegStr HKCU "${UNINSTALL}" "URLInfoAbout" "https://github.com/saitatter/vertex-note"
	WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
	WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
	WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
	WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
	WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1

	CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${PROGRAM}"
	!insertmacro RefreshAssociations
SectionEnd

Section /o "Open .xopp files by default" SectionDefault
	WriteRegStr HKCU "Software\Classes\.xopp" "" "${ID}.Document"
	!insertmacro RefreshAssociations
SectionEnd

; Settings and documents of the user are left alone.
Section "Uninstall"
	Delete "$INSTDIR\${PROGRAM}"
	Delete "$INSTDIR\LICENSE"
	Delete "$INSTDIR\uninstall.exe"
	RMDir "$INSTDIR"
	Delete "$SMPROGRAMS\${NAME}.lnk"
	!insertmacro Withdraw ".xopp" "Document"
	!insertmacro Withdraw ".pdf" "Pdf"
	DeleteRegKey HKCU "${UNINSTALL}"
	DeleteRegKey HKCU "${SETTINGS}"
	!insertmacro RefreshAssociations
SectionEnd
