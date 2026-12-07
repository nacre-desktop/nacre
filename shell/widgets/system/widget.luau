-- SPDX-License-Identifier: GPL-3.0-only
-- W0 placeholder: Today's processor, memory and storage readings as plain text; the final look replaces it.
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local visual=require("../desktop-visuals")
local sp,tx=kit.tokens.spacing,kit.tokens.text
local gauges={{"cpu","bead.dashboard.gauge-cpu"},{"memory","bead.dashboard.gauge-memory"},{"storage","bead.dashboard.gauge-storage"}}
local function bar(_props,_settings,_data)
    return ui.Row{id="system",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","monitoring","system")}
end
local function desktop(props,_settings,_data)
    local w,h=visual.slot(props.instance,320,160)
    local rows={}
    for _,gauge in gauges do
        table.insert(rows,ui.Row{id="gauge-"..gauge[1],width="fill",height=24,align="center",gap=sp.sm,
            ui.Text{id="label",text=ui.tr(gauge[2]),width=0,grow=1,height=20,font_size=tx.body*4/3,color=visual.secondary},
            ui.Text{id="value",text=ui.bind("dashboard.gauge."..gauge[1]..".value"),width=80,height=20,font_size=tx.body*4/3,text_align="right",color=visual.text}})
    end
    return visual.reference_glass("system-desktop",w,h,sp.lg,{
        ui.Column{id="system-layout",width="fill",height="fill",gap=sp.sm,justify="center",table.unpack(rows)}})
end
return {id="system",title="System",icon="monitoring",category="system",
    data={topics={"dashboard.system"},actions={}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="placeholder",styles={placeholder={title="Placeholder",min_span=1,max_span=1200,preferred_span=320,preferred_height=160,render=desktop}}}}}
