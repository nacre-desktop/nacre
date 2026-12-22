-- SPDX-License-Identifier: GPL-3.0-only
local c=require("../context")
local ui=c.ui
local kit=c.kit
local t=c.t
local status_text=c.status_text
local popouts=c.popouts
local status_glyph=c.status_glyph
local visual=require("../desktop-visuals")
local function bar(props,settings,_data)
    local style=props.form_style
    local glyph=ui.resolve_for_check(ui.bind("bead.desktop.battery")) or "battery_unknown"
    -- No battery in this machine (the host sends an empty glyph): no module. The pill skips it.
    if glyph=="" then return nil end
    local value=ui.resolve_for_check(ui.bind("bead.desktop.battery.value")) or ""
    -- D1 colour rule while on battery: warn (peach stands in for the Orient warn role, kit ask 6) at <= 20 %,
    -- error at <= 8 %; the percent appears in those two states, the value style and when Settings turns "Show percentages in the bar" on.
    local level=tonumber(value)
    local plugged=ui.resolve_for_check(ui.bind("bead.desktop.battery.plugged"))==true
    local draining=level and not plugged
    local tone=draining and (level<=8 and "error" or level<=20 and "peach") or nil
    local shown=ui.resolve_for_check(ui.bind("bar.status.percent"))==true
    local box=t.icon_font*t.line_height
    local content=(tone or shown or style=="icon+value") and value~="" and value.." %" or style=="icon+text" and "Battery" or nil
    local width=content and math.ceil(ui.text_width(content,"IBM Plex Sans",t.detail_font)) or 0
    return (popouts and kit.StatusIcon or ui.Row){id="battery",direction="row",height=t.status_height,radius=t.status_radius,gap=content and t.item_gap or 0,padding=0,padding_left=t.status_padding,padding_right=t.status_count_padding,fill="transparent",hover_fill=c.hover_tint,align="center",justify="center",
        aria_label=ui.tr("bead.bar.open-battery"),on_activate=popouts and ui.action("status.pill.open","battery") or nil,
        status_glyph("glyph",ui.bind("bead.desktop.battery"),"battery",tone),
        -- Round 4: the level glyph keeps its fill in every state; the charger is a small bolt over its corner, in its own accent.
        ui.Text{id="bolt",position="absolute",left=t.status_padding+t.icon_width-10,top=(t.status_height-box)/2+box-13,width=12,height=12,visible=ui.bind("bead.desktop.battery.plugged"),text="bolt",family="Material Symbols Rounded",font_size=11,text_align="center",color=t.glyph_tone},
        content and status_text{id="battery-value",text=content,width=width,font_size=t.detail_font,color=tone or t.glyph_tone} or nil,
    }
end
local function desktop(props,_settings,_data)
    local style=props.form_style or "ring"
    local value=ui.resolve_for_check(ui.bind("bead.desktop.battery.value")) or ""
    local percent=tonumber(string.match(tostring(value),"%d+"))
    local w,h=visual.slot(props.instance,320,190)
    if not percent then
        -- No battery in this machine (an empty glyph from the host), or no reading yet: one calm line, no 0 %.
        local none=ui.resolve_for_check(ui.bind("bead.desktop.battery"))==""
        return visual.reference_glass("battery-desktop",w,h,kit.tokens.spacing.lg,{ui.Column{id="battery-empty",width="fill",height="fill",justify="center",
            ui.Text{id="unavailable",text=ui.tr(none and "bead.widgets.battery-none" or "bead.panel.battery-level-unknown"),width="fill",height=math.ceil(kit.tokens.text.body*1.8),
                font_size=kit.tokens.text.body*4/3,text_align="center",color="onSurfaceVariant"}}})
    end
    local charging=ui.resolve_for_check(ui.bind("bead.desktop.battery.plugged"))==true and ui.tr("bead.panel.battery-charging") or ""
    local gauge=visual.ring("battery-gauge",math.min(h,280),percent,charging,nil)
    if style=="frameless" then
        local reading=tostring(percent)
        -- 84 px digits in the 104 px row (a shorter row cuts them), and the suffix right after the number.
        local reading_width=math.ceil(ui.text_width(reading,visual.display_font,84,visual.display_weight))+kit.tokens.spacing.md
        local tone=visual.tone(props.instance)
        return ui.Column{id="battery-line",width=w,height=h,fill=tone.scrim or "transparent",radius=tone.scrim and visual.radius or nil,justify="center",gap=kit.tokens.spacing.sm,
            ui.Row{id="battery-reading",width="fill",height=104,align="center",gap=kit.tokens.spacing.sm,
                visual.display("value",reading,reading_width,104,84,tone.ink,tone.shadow),
                visual.shadow_text("suffix","% battery","fill",34,kit.tokens.text.body*4/3,tone.ink,tone.shadow or false)},
            ui.Box{id="battery-track",width=300,height=4,fill=ui.alpha(tone.ink,.25),radius=2,
                ui.Box{id="battery-fill",position="absolute",left=0,top=0,width=300*percent/100,height=4,fill="primaryVivid",radius=2}}}
    end
    if style=="card" then
        return visual.reference_glass("battery-desktop",w,h,kit.tokens.spacing.lg,{
            ui.Row{id="battery-heading",width="fill",height=24,align="center",justify="space-between",
                ui.Text{id="title",text=ui.tr("bead.widgets.battery-title"),font_size=kit.tokens.text.body*4/3,color="secondary"},
                ui.Text{id="charging-note",text=charging,font_size=kit.tokens.text.caption*4/3,color="primary"}},
            ui.Row{id="battery-value-row",width="fill",height=80,align="center",gap=2,
                visual.display("value",tostring(percent),ui.text_width(tostring(percent),visual.display_font,64),78,64,"onSurface"),
                ui.Text{id="percent",text="%",width=20,height=42,font_size=26,font_weight=300,family=visual.display_font,color="onSurface"}},
            ui.Box{id="battery-track",width="fill",height=8,fill=ui.alpha("onSurface",.14),radius=4,
                ui.Box{id="battery-fill",position="absolute",left=0,top=0,width=(w-52)*percent/100*.55,height=8,fill="primaryVivid",radius=4},
                ui.Box{id="battery-fill-mid",position="absolute",left=(w-52)*percent/100*.55,top=0,width=(w-52)*percent/100*.25,height=8,fill=ui.tint("primaryVivid","secondaryVivid",.4),radius=4},
                ui.Box{id="battery-fill-end",position="absolute",left=(w-52)*percent/100*.80,top=0,width=(w-52)*percent/100*.20,height=8,fill=ui.tint("secondaryVivid","tertiaryVivid",.3),radius=4}}})
    end
    return ui.Column{id="battery-ring-layout",width=w,height=h,fill="transparent",align="center",justify="center",
            ui.Box{id="battery-ring",width=math.min(h,280),height=math.min(h,280),fill="transparent",gauge}}
end
local function style(title,preferred,render) return {title=title,min_span=1,max_span=60,preferred_span=preferred,render=render} end
return {id="battery",title="Battery",icon="battery_full",category="status",data={topics={},actions={}},settings={},defaults={},budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon=style("Icon",1,bar),["icon+value"]=style("Icon + value",2,bar),["icon+text"]=style("Icon + text",2,bar)}},
        desktop={default_style="ring",styles={status={title="Stored status",min_span=1,max_span=1200,preferred_span=300,preferred_height=120,hidden=true,render=function(p,s,d) p.form_style="ring"; return desktop(p,s,d) end},
            ring={title="Ring",min_span=1,max_span=1200,preferred_span=320,preferred_height=300,render=function(props,s,d) props.form_style="ring"; return desktop(props,s,d) end},
            card={title="Card",min_span=1,max_span=1200,preferred_span=360,preferred_height=220,render=function(props,s,d) props.form_style="card"; return desktop(props,s,d) end},
            pearl={title="Legacy gauge alias",min_span=1,max_span=1200,preferred_span=320,preferred_height=220,hidden=true,render=function(props,s,d) props.form_style="card"; return desktop(props,s,d) end},
            frameless={title="Line",min_span=1,max_span=1200,preferred_span=420,preferred_height=190,render=function(props,s,d) props.form_style="frameless"; return desktop(props,s,d) end}}},
        panel={styles={battery={view="battery"}}}}
}
