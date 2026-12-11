-- SPDX-License-Identifier: GPL-3.0-only
-- `control.open` (D.1): the quick dropdown's "Open control centre"; the host routes it to the control centre's tab.
return {stores={["panel.open"]=true,["cc.src"]={},["cc.audio_devices"]={},["cc.streams"]={},["audio.peak"]=0,["audio.peak_on"]=false,["cc.message"]="",["panel.page"]="output"},actions={["cc.do"]=function(_) end,["control.open"]=function(_) end,close=function(s) s["panel.open"]=false end},computed={}}
