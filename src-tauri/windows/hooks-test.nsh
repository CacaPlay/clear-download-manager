!include "${__FILEDIR__}\torrent-association.nsh"

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro CDM_REGISTER_TORRENT "CacaPlay.CDM.Test.Torrent" "Clear Download Manager Test" "Software\CacaPlay\CDM-Test\Capabilities"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro CDM_UNREGISTER_TORRENT "CacaPlay.CDM.Test.Torrent" "Clear Download Manager Test" "Software\CacaPlay\CDM-Test\Capabilities"
!macroend
