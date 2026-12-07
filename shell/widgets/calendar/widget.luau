-- SPDX-License-Identifier: GPL-3.0-only
-- W0 placeholder: the browsed month and the next events as plain text; the final look replaces it.
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local visual=require("../desktop-visuals")
local sp,tx=kit.tokens.spacing,kit.tokens.text
local months={"bead.common.month-january","bead.common.month-february","bead.common.month-march","bead.common.month-april","bead.common.month-may","bead.common.month-june","bead.common.month-july","bead.common.month-august","bead.common.month-september","bead.common.month-october","bead.common.month-november","bead.common.month-december"}
local function bar(_props,_settings,_data)
    return ui.Row{id="calendar",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","calendar_month","calendar")}
end
local function desktop(props,_settings,_data)
    local w,h=visual.slot(props.instance,320,240)
    local ready=ui.resolve_for_check(ui.bind("calendar.ready"))==true
    local month=months[ui.resolve_for_check(ui.bind("calendar.month"))] or months[1]
    local title=ui.tr("bead.common.month-year",{month=ui.tr(month),year=ui.resolve_for_check(ui.bind("calendar.year"))})
    local function step(id,glyph,label,delta)
        return kit.IconButton{id=id,text=glyph,aria_label=label,width=30,height=30,padding=0,radius=15,fill="transparent",
            hover_fill=ui.alpha("onSurface",.08),font_size=kit.tokens.icons.medium*4/3,text_align="center",
            on_activate=ready and ui.action("calendar_month",delta) or nil}
    end
    local events={}
    for index,row in ui.resolve_for_check(ui.bind("dashboard.rows")) or {} do
        if index>4 then break end
        table.insert(events,ui.Text{id="event-"..index,text=tostring(row.detail or "").."  "..tostring(row.value or "").."  "..tostring(row.label or ""),
            width="fill",height=20,font_size=tx.caption*4/3,color=visual.text})
    end
    if #events==0 then
        table.insert(events,ui.Text{id="events-note",text=ui.bind("dashboard.detail"),width="fill",height=20,font_size=tx.caption*4/3,color=visual.secondary})
    end
    return visual.reference_glass("calendar-desktop",w,h,sp.lg,{
        ui.Column{id="calendar-layout",width="fill",height="fill",gap=sp.sm,
            ui.Row{id="month",width="fill",height=30,align="center",gap=sp.xs,
                step("previous","chevron_left",ui.tr("bead.panel.calendar-previous"),-1),
                ui.Text{id="title",text=ready and title or ui.tr("bead.widgets.calendar-title"),width=0,grow=1,height=24,
                    font_size=tx.body*4/3,text_align="center",color=visual.text},
                step("next","chevron_right",ui.tr("bead.panel.calendar-next"),1)},
            ui.Column{id="events",width="fill",height=0,grow=1,gap=sp.xs,table.unpack(events)}}})
end
return {id="calendar",title="Calendar",icon="calendar_month",category="desktop",
    data={topics={"dashboard.calendar"},actions={"calendar_month"}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="placeholder",styles={placeholder={title="Placeholder",min_span=1,max_span=1200,preferred_span=320,preferred_height=240,render=desktop}}}}}
