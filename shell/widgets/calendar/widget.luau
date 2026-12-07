-- SPDX-License-Identifier: GPL-3.0-only
-- Desktop calendar tile: the browsed month as Today's Sunday-first grid, today on an accent disc.
-- Today's grid is computed by its behavior, which the canvas does not load, so the tile builds it from the same stores.
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local visual=require("../desktop-visuals")
local sp,tx=kit.tokens.spacing,kit.tokens.text
local months={"bead.common.month-january","bead.common.month-february","bead.common.month-march","bead.common.month-april","bead.common.month-may","bead.common.month-june","bead.common.month-july","bead.common.month-august","bead.common.month-september","bead.common.month-october","bead.common.month-november","bead.common.month-december"}
local weekdays={"bead.common.weekday-short-sun","bead.common.weekday-short-mon","bead.common.weekday-short-tue","bead.common.weekday-short-wed","bead.common.weekday-short-thu","bead.common.weekday-short-fri","bead.common.weekday-short-sat"}
local function bar(_props,_settings,_data)
    return ui.Row{id="calendar",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","calendar_month","calendar")}
end
local function days_in(year,month)
    if month==2 then return year%4==0 and (year%100~=0 or year%400==0) and 29 or 28 end
    return ({31,28,31,30,31,30,31,31,30,31,30,31})[month]
end
local function desktop(props,_settings,_data)
    local w,h=visual.slot(props.instance,360,240)
    local tone=visual.tone(props.instance)
    local function get(key) return ui.resolve_for_check(ui.bind("calendar."..key)) end
    local year,month=get("year"),get("month")
    local ready=get("ready")==true and months[month]~=nil and year>=1 and year<=9999
    local pad=math.min(sp.xl,w*.05,h*.075)
    local inner_w,inner_h=w-2*pad,h-2*pad
    local head_h=math.min(28,inner_h*.14)
    local title_size=math.min(tx.body*4/3,head_h*.6)
    local function part(id,text,color,weight)
        return ui.Text{id=id,text=text,width=math.ceil(ui.text_width(text,visual.body_font,title_size,weight)),height=math.ceil(title_size*1.35),
            font_size=title_size,font_weight=weight,color=color}
    end
    local function step(id,glyph,label,delta)
        return kit.IconButton{id=id,text=glyph,aria_label=label,width=head_h,height=head_h,padding=0,radius=head_h/2,fill="transparent",
            hover_fill=ui.alpha("onSurface",.08),color="onSurfaceVariant",font_size=math.min(kit.tokens.icons.medium*4/3,head_h*.72),text_align="center",
            on_activate=ui.action("calendar_month",delta)}
    end
    local header={id="month",width="fill",height=head_h,align="center"}
    local body
    if not ready then
        table.insert(header,part("title",ui.tr("bead.widgets.calendar-title"),"onSurface",500))
        body=ui.Column{id="calm",width="fill",height=0,grow=1,justify="center",
            ui.Text{id="unavailable",text=ui.tr("bead.panel.calendar-unavailable"),width="fill",height=math.ceil(tx.body*4/3*1.35),
                font_size=tx.body*4/3,text_align="center",color="onSurfaceVariant"}}
    else
        -- The month name carries the accent wherever the translation puts it.
        local name=ui.tr(months[month])
        local title=ui.tr("bead.common.month-year",{month=name,year=year})
        local from,to=string.find(title,name,1,true)
        if from then
            if from>1 then table.insert(header,part("before",string.sub(title,1,from-1),"onSurface",400)) end
            table.insert(header,part("name",name,"primary",500))
            if to<#title then table.insert(header,part("after",string.sub(title,to+1),"onSurface",400)) end
        else
            table.insert(header,part("title",title,"onSurface",500))
        end
        table.insert(header,ui.Box{id="spacer",width=0,grow=1,height=1})
        table.insert(header,step("previous","chevron_left",ui.tr("bead.panel.calendar-previous"),-1))
        table.insert(header,step("next","chevron_right",ui.tr("bead.panel.calendar-next"),1))
        local week_h=math.min(20,inner_h*.1)
        local cell_w=inner_w/7
        local cell_h=(inner_h-head_h-week_h-2*sp.xs)/6
        local label_size=math.min(tx.caption*4/3,week_h*.7)
        local day_size=math.clamp(cell_h*.55,8,tx.body*4/3)
        local disc=math.max(0,math.min(cell_w,cell_h)-1)
        local names={id="weekdays",width="fill",height=week_h,align="center"}
        for column=0,6 do
            -- Sunday first, as Today's grid; the weekend takes the accent.
            table.insert(names,ui.Text{id="weekday-"..column,text=ui.tr(weekdays[column+1]),width=cell_w,height=math.ceil(label_size*1.35),
                font_size=label_size,text_align="center",color=(column==0 or column==6) and "primary" or "onSurfaceVariant"})
        end
        local adjusted=month<3 and year-1 or year
        local first=(adjusted+math.floor(adjusted/4)-math.floor(adjusted/100)+math.floor(adjusted/400)+({0,3,2,5,0,3,5,1,4,6,2,4})[month]+1)%7
        local count,before=days_in(year,month),days_in(month==1 and year-1 or year,month==1 and 12 or month-1)
        local ty,tm,td=string.match(tostring(get("today") or ""),"^(%d%d%d%d)%-(%d%d)%-(%d%d)$")
        local today=tonumber(ty)==year and tonumber(tm)==month and tonumber(td) or nil
        local text_h=math.ceil(day_size*1.35)
        local cells={id="days",width=inner_w,height=6*cell_h,columns=7,row_height=cell_h}
        for index=0,41 do
            local day=index-first+1
            local inside=day>=1 and day<=count
            local cell={id="day-"..index,width=cell_w,height=cell_h}
            if inside and day==today then
                table.insert(cell,ui.Box{id="today",position="absolute",left=(cell_w-disc)/2,top=(cell_h-disc)/2,width=disc,height=disc,radius=disc/2,fill="primaryVivid"})
            end
            table.insert(cell,ui.Text{id="label",position="absolute",left=0,top=(cell_h-text_h)/2,width=cell_w,height=text_h,
                text=tostring(inside and day or day<1 and day+before or day-count),font_size=day_size,font_weight=inside and day==today and 600 or 400,text_align="center",
                color=inside and (day==today and "onPrimaryVivid" or "onSurface") or ui.alpha("onSurfaceVariant",.5)})
            table.insert(cells,ui.Box(cell))
        end
        body=ui.Column{id="month-grid",width="fill",height=0,grow=1,gap=sp.xs,ui.Row(names),ui.Grid(cells)}
    end
    -- Over a wallpaper the palette's ink does not read on, the tile closes up so its own text still does.
    return ui.Column{id="calendar-desktop",width=w,height=h,padding=pad,gap=sp.xs,radius=visual.radius,
        fill=ui.alpha("surfaceContainer",tone.ink=="onSurface" and not tone.scrim and .8 or .94),
        border_width=1,border_color=ui.alpha("outlineVariant",.35),ui.Row(header),body}
end
return {id="calendar",title="Calendar",icon="calendar_month",category="desktop",
    data={topics={"dashboard.calendar"},actions={"calendar_month"}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="tile",styles={tile={title="Tile",min_span=1,max_span=1200,preferred_span=360,preferred_height=240,render=desktop}}}}}
