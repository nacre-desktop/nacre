-- SPDX-License-Identifier: GPL-3.0-only
-- Panel-apps D.1: the recording indicator (B0199) as a bar module. It draws only while a recording runs (and on its
-- Widgets app gallery card), so a status pill it shares looks as before at rest; a click stops the recording.
local c=require("../context")
local ui=c.ui
local function bar(props,_settings,_data)
    local recording=ui.resolve_for_check(ui.bind("bar.recording"))==true
    local card=string.sub(props.instance.iid or "",1,8)=="preview-"
    if not (recording or card) then return nil end
    local node=require("../../bar/recording")(ui.resolve_for_check(ui.bind("bar.recording.shape")) or "")[1]
    if card then node.props.visible=true end
    return node
end
return {id="recorder",title="Recorder",icon="radio_button_checked",category="status",data={topics={},actions={}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}}}}
