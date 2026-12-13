; Advertise a candidate handler only. Windows keeps the user's default choice.
!macro CDM_REGISTER_TORRENT PROGID LABEL CAPABILITIES
  WriteRegStr HKCU "Software\Classes\${PROGID}" "" "BitTorrent (.torrent)"
  WriteRegStr HKCU "Software\Classes\${PROGID}\Application" "ApplicationName" "${LABEL}"
  WriteRegStr HKCU "Software\Classes\${PROGID}\DefaultIcon" "" '"$INSTDIR\${MAINBINARYNAME}.exe",0'
  WriteRegStr HKCU "Software\Classes\${PROGID}\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --open-torrent "%1"'
  WriteRegStr HKCU "Software\Classes\.torrent\OpenWithProgids" "${PROGID}" ""
  WriteRegStr HKCU "${CAPABILITIES}" "ApplicationName" "${LABEL}"
  WriteRegStr HKCU "${CAPABILITIES}" "ApplicationDescription" "Clear Download Manager (.torrent)"
  WriteRegStr HKCU "${CAPABILITIES}\FileAssociations" ".torrent" "${PROGID}"
  WriteRegStr HKCU "Software\RegisteredApplications" "${LABEL}" "${CAPABILITIES}"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro CDM_UNREGISTER_TORRENT PROGID LABEL CAPABILITIES
  DeleteRegValue HKCU "Software\RegisteredApplications" "${LABEL}"
  DeleteRegKey HKCU "${CAPABILITIES}"
  DeleteRegValue HKCU "Software\Classes\.torrent\OpenWithProgids" "${PROGID}"
  DeleteRegKey HKCU "Software\Classes\${PROGID}"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
