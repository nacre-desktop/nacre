-- SPDX-License-Identifier: GPL-3.0-only
-- System tile: Today's processor, memory and storage readings as three rings in a row.
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local visual=require("../desktop-visuals")
local sp,tx,T=kit.tokens.spacing,kit.tokens.text,kit.tokens
-- The System page's glyphs.
local gauges={{"cpu","bead.dashboard.gauge-cpu","memory"},{"memory","bead.dashboard.gauge-memory","storage"},{"storage","bead.dashboard.gauge-storage","hard_drive"}}
local READING,LABEL=32,18
local function bar(_props,_settings,_data)
    return ui.Row{id="system",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","monitoring","system")}
end
local function desktop(props,_settings,_data)
    local w,h=visual.slot(props.instance,360,160)
    local pad=sp.lg
    local column=math.max(0,w-2*pad)/3
    local ring=math.floor(math.max(0,math.min(column-sp.md,h-2*pad-READING-LABEL,120)))
    local stroke=math.max(3,ring*.09)
    local glyph=math.floor(ring*.34)
    -- No system data yet (or none on this device): the list is empty and every reading is "—".
    local ready=#(ui.resolve_for_check(ui.bind("dashboard.gauges")) or {})>0
    local columns={}
    for _,gauge in gauges do
        local id=gauge[1]
        -- Reading and arc are bound stores: a new sample patches them without a Luau run.
        table.insert(columns,ui.Column{id="gauge-"..id,width=column,height="fill",align="center",justify="center",
            aria_label=not ready and ui.tr("bead.dashboard.gauge-unavailable") or nil,
            ui.Box{id="ring",width=ring,height=ring,shrink=0,
                ui.Arc{id="track",position="absolute",left=0,top=0,width=ring,height=ring,start_angle=-90,sweep_angle=360,
                    stroke_width=stroke,color=ui.alpha("primaryVivid",.15),round_caps=true},
                ui.Arc{id="amount",position="absolute",left=0,top=0,width=ring,height=ring,start_angle=-90,
                    sweep_angle=ui.bind("dashboard.gauge."..id..".sweep"),stroke_width=stroke,color="primaryVivid",round_caps=true},
                ui.Text{id="glyph",position="absolute",left=(ring-glyph)/2,top=(ring-glyph)/2,width=glyph,height=glyph,text=gauge[3],
                    family=T.fonts.icon,font_size=glyph,text_align="center",color="onSurfaceVariant"}},
            ui.Text{id="value",text=ui.bind("dashboard.gauge."..id..".value"),width="fill",height=READING,shrink=0,font_size=tx.headline*4/3,
                font_weight=500,family=visual.display_font,text_align="center",color=ready and "onSurface" or "onSurfaceVariant"},
            ui.Text{id="label",text=ui.tr(gauge[2]),width="fill",height=LABEL,shrink=0,font_size=tx.caption*4/3,text_align="center",color="onSurfaceVariant"}})
    end
    return visual.reference_glass("system-desktop",w,h,pad,{
        ui.Row{id="system-layout",width="fill",height="fill",align="center",clip_children=true,table.unpack(columns)}})
end
return {id="system",title="System",icon="monitoring",category="system",
    data={topics={"dashboard.system"},actions={}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="tile",styles={tile={title="Tile",min_span=1,max_span=1200,preferred_span=360,preferred_height=160,render=desktop}}}}}
