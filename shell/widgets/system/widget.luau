-- SPDX-License-Identifier: GPL-3.0-only
-- System tile: Today's processor, memory and storage readings as three rings on a lacquer tile,
-- one palette accent each, with a pearl where each ring closes.
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local visual=require("../desktop-visuals")
local sp=kit.tokens.spacing
local gauges={{"cpu","bead.dashboard.gauge-cpu","primary"},{"memory","bead.dashboard.gauge-memory","secondary"},{"storage","bead.dashboard.gauge-storage","tertiary"}}
local LABEL=16
local function bar(_props,_settings,_data)
    return ui.Row{id="system",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","monitoring","system")}
end
local function desktop(props,_settings,_data)
    -- Required here, not at load: the bar loads this package but never draws its desktop form.
    local L=require("../media/look")
    local w,h=visual.slot(props.instance,360,160)
    local pad=sp.xl
    local column=math.max(0,w-2*pad)/3
    local ring=math.floor(math.max(0,math.min(column-sp.md,h-2*pad-LABEL-sp.sm,132)))
    local stroke=math.max(3,ring*.07)
    local clasp=stroke*2
    local size=ring*.27
    local text_h=math.ceil(size*1.35)
    -- No system data yet (or none on this device): the list is empty and every reading is "—".
    local ready=#(ui.resolve_for_check(ui.bind("dashboard.gauges")) or {})>0
    local columns={}
    for _,gauge in gauges do
        local id=gauge[1]
        -- Reading and arc are bound stores: a new sample patches them without a Luau run.
        table.insert(columns,ui.Column{id="gauge-"..id,width=column,height="fill",gap=sp.sm,align="center",justify="center",
            aria_label=not ready and ui.tr("bead.dashboard.gauge-unavailable") or nil,
            ui.Box{id="ring",width=ring,height=ring,shrink=0,
                ui.Arc{id="track",position="absolute",left=0,top=0,width=ring,height=ring,start_angle=-90,sweep_angle=360,
                    stroke_width=stroke,color=ui.alpha("onSurface",.10)},
                ui.Arc{id="amount",position="absolute",left=0,top=0,width=ring,height=ring,start_angle=-90,
                    sweep_angle=ui.bind("dashboard.gauge."..id..".sweep"),stroke_width=stroke,color=gauge[3],round_caps=true},
                L.pearl_dot("clasp",(ring-clasp)/2,(stroke-clasp)/2,clasp),
                ui.Text{id="value",position="absolute",left=0,top=(ring-text_h)/2,width=ring,height=text_h,text=ui.bind("dashboard.gauge."..id..".value"),
                    font_size=size,font_weight=visual.display_weight,family=visual.display_font,text_align="center",color=ready and "onSurface" or "onSurfaceVariant"}},
            L.kicker("label",ui.tr(gauge[2]),column,"onSurfaceVariant","center")})
    end
    return L.lacquer("system-desktop",w,h,pad,{
        ui.Row{id="system-layout",width="fill",height="fill",align="center",clip_children=true,table.unpack(columns)}},"secondary")
end
return {id="system",title="System",icon="monitoring",category="system",
    data={topics={"dashboard.system"},actions={}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="tile",styles={tile={title="Tile",min_span=1,max_span=1200,preferred_span=360,preferred_height=160,render=desktop}}}}}
