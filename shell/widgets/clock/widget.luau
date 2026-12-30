-- SPDX-License-Identifier: GPL-3.0-only
local c=require("../context")
local ui=c.ui
local kit=c.kit
local measure=require("bead.widgets.measure")
local status_text=c.status_text
local popouts=c.popouts
local t=c.t
local visual=require("../desktop-visuals")
local clock_font="IBM Plex Sans"
-- Whole pixels, as each drawn label box (context.whole_width), so the widest value still fits.
local time_max=math.ceil(math.max(t.clock_min_width,ui.text_width("23:59",clock_font,t.clock_font),
    ui.text_width("11:59 PM",clock_font,t.clock_font),ui.text_width("12:59 PM",clock_font,t.clock_font)))
local seconds_max=math.ceil(math.max(ui.text_width("23:59:59",clock_font,t.clock_font),ui.text_width("12:59:59 PM",clock_font,t.clock_font)))
local date_max=math.ceil(math.max(ui.text_width("9999-12-31",clock_font,t.detail_font),ui.text_width("8888-88-88",clock_font,t.detail_font),ui.text_width("0000-00-00",clock_font,t.detail_font)))+kit.tokens.spacing.hairline
local date_content_max=time_max+t.item_gap+date_max
-- The widest a 24-hour time measures, whatever its digits: the interface font's digits need not share one width.
local widest_digit,widest_digit_width="0",0
for digit=0,9 do
    local width=ui.text_width(tostring(digit),clock_font,t.clock_font)
    if width>widest_digit_width then widest_digit,widest_digit_width=tostring(digit),width end
end
local time24_max=ui.text_width((string.gsub("00:00","0",widest_digit)),clock_font,t.clock_font)
local seconds24_max=ui.text_width((string.gsub("00:00:00","0",widest_digit)),clock_font,t.clock_font)
-- The time in onSurface 500; no calendar glyph and no divider (the item keeps the same 7 px padding as every status icon).
local function reserve_clock(content_width)
    return t.status_padding+t.status_count_padding+content_width
end
local function clock_with_seconds(time,seconds)
    local suffix=string.match(seconds,"^%d%d:%d%d:(%d%d)$")
    if not suffix then return time end
    local prefix,meridiem=string.match(time,"^(.-)(%s+[AP]M)$")
    if prefix then return prefix..":"..suffix..meridiem end
    return time..":"..suffix
end
local months={"bead.common.month-january","bead.common.month-february","bead.common.month-march","bead.common.month-april","bead.common.month-may","bead.common.month-june","bead.common.month-july","bead.common.month-august","bead.common.month-september","bead.common.month-october","bead.common.month-november","bead.common.month-december"}
local weekdays={"bead.common.weekday-long-sunday","bead.common.weekday-long-monday","bead.common.weekday-long-tuesday","bead.common.weekday-long-wednesday","bead.common.weekday-long-thursday","bead.common.weekday-long-friday","bead.common.weekday-long-saturday"}
local function date_parts(iso)
    local y,m,d=string.match(iso,"^(%d%d%d%d)%-(%d%d)%-(%d%d)$")
    if not y then return iso,"",nil end
    local year,month,day=tonumber(y),tonumber(m),tonumber(d)
    if month<1 or month>12 or day<1 or day>31 then return iso,"",nil end
    local adjusted=month<3 and year-1 or year
    local offsets={0,3,2,5,0,3,5,1,4,6,2,4}
    local weekday=(adjusted+math.floor(adjusted/4)-math.floor(adjusted/100)+math.floor(adjusted/400)+offsets[month]+day)%7
    local weekday_text=ui.tr(weekdays[weekday+1])
    local month_text=ui.tr(months[month])
    return ui.tr("bead.dashboard.date-line",{weekday=weekday_text,day=day,month=month_text}),weekday_text,day
end
-- Days since 1970-01-01 (proleptic Gregorian), so analog hands can use one unwrapped
-- angle and never sweep backwards at 12 o'clock or 59 minutes.
local function days_from_civil(y,m,d)
    if m<=2 then y-=1 end
    local era=math.floor(y/400)
    local yoe=y-era*400
    local doy=math.floor((153*((m+9)%12)+2)/5)+d-1
    return era*146097+yoe*365+math.floor(yoe/4)-math.floor(yoe/100)+doy-719468
end
local function minutes_of_day(time_text)
    local hours,minutes=string.match(time_text,"^(%d%d?):(%d%d)")
    hours,minutes=tonumber(hours) or 0,tonumber(minutes) or 0
    local meridiem=string.match(time_text,"([AaPp])[Mm]%s*$")
    if meridiem then hours=hours%12+((meridiem=="P" or meridiem=="p") and 12 or 0) end
    return hours*60+minutes
end
local function absolute_minutes(iso,time_text)
    local y,m,d=string.match(iso,"^(%d%d%d%d)%-(%d%d)%-(%d%d)$")
    local days=y and days_from_civil(tonumber(y),tonumber(m),tonumber(d)) or 0
    return days*1440+minutes_of_day(time_text)
end
-- The bar's time stays bound: Bead patches a tick into the text node and re-runs the bar only when a width the
-- view measured from the text changes. `text` is the bound 24-hour time ("HH:MM"), whose widest form is known.
local function bound24(text)
    return type(text)=="table" and ui.resolve_for_check(ui.bind("bar.clock.twelve"))~=true
end
-- The seconds text. On a 24-hour clock it is the daemon's own "HH:MM:SS", so it stays bound and each second patches
-- it; a 12-hour clock, a preview sample or a clock with no seconds yet composes it from the two values it reads.
local function seconds_text()
    local seconds=ui.bind("bead.desktop.clock.seconds")
    if bound24(seconds) and ui.text_width(seconds,clock_font,t.clock_font)>0 then return seconds end
    return clock_with_seconds(ui.resolve_for_check(ui.bind("bar.clock.text")) or "",ui.resolve_for_check(seconds) or "")
end
-- `text` (bound or not) as it is when it fits `width`; only a text too wide for its box is read and ellipsized.
local function fit(text,width)
    if width>0 and ui.text_width(text,clock_font,t.clock_font)<=width+.001 then return text end
    return measure.ellipsize(text,width,clock_font,t.clock_font)
end
-- `widest`: the catalogue's width for a style no clock here draws, from the widest 24-hour time instead of the
-- current one, so a tick does not change the catalogue (the same width when the digits share one).
local function natural_content_width(style,widest)
    local time=ui.bind("bar.clock.text")
    widest=widest and bound24(time)
    if style=="time" then
        if bound24(time) and time24_max+1<=t.clock_min_width then return t.clock_min_width end
        return math.max(t.clock_min_width,ui.text_width(fit(time,time_max),clock_font,t.clock_font))
    elseif style=="seconds" then
        if widest then return seconds24_max end
        return ui.text_width(fit(seconds_text(),seconds_max),clock_font,t.clock_font)
    end
    local date=ui.resolve_for_check(ui.bind("bead.desktop.clock.date")) or ""
    local shown_date=measure.ellipsize(date,date_max,clock_font,t.detail_font)
    local time_width=widest and time24_max or ui.text_width(fit(time,time_max),clock_font,t.clock_font)
    local date_width=ui.text_width(shown_date,clock_font,t.detail_font)
    return time_width+date_width+(time_width>0 and date_width>0 and t.item_gap or 0)
end
-- `f(width)` over an out-cubic `ui.animated` width: a plain number while it rests, else a track over the driver (Luau cannot do arithmetic on a marker).
local function follow(drive,rest,f)
    if not drive then return f(rest) end
    local from,to=ui.range(drive)
    if from==to then return f(to) end
    local lo,hi=math.min(from,to),math.max(from,to)
    return ui.track(drive,{lo,hi},{f(lo),f(hi)})
end
local function clock_content(style,instance_id,available_width)
    local time=ui.bind("bar.clock.text")
    local time_capacity=math.min(time_max,available_width or time_max)
    local preview=type(instance_id)=="string" and string.sub(instance_id,1,8)=="preview-"
    if style=="time" then
        local shown,natural=time,math.min(t.clock_min_width,time_capacity)
        -- A 24-hour time the minimum box holds whatever its digits (a pixel spare for kerning) is not measured.
        if not (bound24(time) and time24_max+1<=natural) then
            shown=fit(time,time_capacity)
            natural=math.min(time_capacity,math.max(natural,ui.text_width(shown,clock_font,t.clock_font)))
        end
        -- Keeps the shared key in step with the width, so a switch to the date style animates from here; the marker is unused.
        ui.animated("clock-date-width:"..tostring(instance_id or "clock"),natural,0,"out-cubic")
        return status_text{id="time",text=shown,width=natural,max_width=time_capacity,shrink=0,font_size=t.clock_font,font_weight=500,text_align="center",color=t.clock_tone}
    elseif style=="seconds" then
        local capacity=math.min(seconds_max,available_width or seconds_max)
        local value=seconds_text()
        local natural=ui.text_width(fit(value,capacity),clock_font,t.clock_font)
        -- Ellipsized once at the target; only the box moves.
        local target=math.min(capacity,natural)
        local width=follow(not preview and ui.animated("clock-seconds-width:"..tostring(instance_id or "clock"),natural,.18,"out-cubic") or nil,natural,function(w) return math.min(capacity,w) end)
        local shown=fit(value,target)
        return status_text{id="time-seconds",text=shown,width=width,max_width=capacity,shrink=0,font_size=t.clock_font,font_weight=500,text_align="center",color=t.clock_tone}
    end
    local date=ui.resolve_for_check(ui.bind("bead.desktop.clock.date")) or ""
    local capacity=math.min(date_content_max,available_width or date_content_max)
    local time_natural=math.ceil(ui.text_width(fit(time,time_max),clock_font,t.clock_font))
    local date_natural=math.ceil(ui.text_width(measure.ellipsize(date,date_max,clock_font,t.detail_font),clock_font,t.detail_font))
    local target_time=math.min(time_natural,capacity)
    local target_date=math.min(date_natural,math.max(0,capacity-target_time-(date_natural>0 and t.item_gap or 0)))
    local target=target_time+target_date+(target_date>0 and target_time>0 and t.item_gap or 0)
    local drive=not preview and ui.animated("clock-date-width:"..tostring(instance_id or "clock"),target,.18,"out-cubic") or nil
    -- The widths derived from the row width are tracks over the same driver; the text is ellipsized once, at the target widths.
    local function time_at(w) w=math.min(capacity,w); return math.min(time_natural,math.max(0,w-(w>time_natural and t.item_gap or 0))) end
    local function date_at(w) w=math.min(capacity,w); return math.min(date_natural,math.max(0,w-time_at(w)-(time_at(w)>0 and t.item_gap or 0))) end
    local width=follow(drive,target,function(w) return math.min(capacity,w) end)
    local time_width=follow(drive,target,time_at)
    local date_width=follow(drive,target,date_at)
    local gap=follow(drive,target,function(w) return date_at(w)>0 and time_at(w)>0 and t.item_gap or 0 end)
    local date_node=status_text{id="date",text=measure.ellipsize(date,date_at(target),clock_font,t.detail_font),width=date_width,max_width=date_width,shrink=0,font_size=t.detail_font,color="ink2"}
    local time_node=status_text{id="time",text=fit(time,time_at(target)),width=time_width,max_width=time_width,shrink=0,font_size=t.clock_font,font_weight=500,text_align="center",color=t.clock_tone}
    return ui.Row{id="time-date",width=width,height=t.status_height,radius=t.status_radius,gap=gap,align="center",time_node,date_node}
end
local function bar(props,settings,_data)
    local style=props.form_style
    local inner_capacity=props.available_width and math.max(0,props.available_width-t.status_padding-t.status_count_padding) or nil
    local content=clock_content(style,props.instance and props.instance.iid,inner_capacity)
    return (popouts and kit.Button or ui.Row){id="clock",height=t.status_height,direction=popouts and "row" or nil,padding=0,padding_left=t.status_padding,padding_right=t.status_count_padding,align="center",justify="start",fill="transparent",hover_fill=c.hover_tint,radius=t.status_radius,aria_label=popouts and ui.tr("bead.bar.open-calendar") or nil,on_activate=popouts and ui.action("view.open","calendar") or nil,
        content,
    }
end
local function desktop(props,_settings,_data)
    local style=props.form_style or "digital"
    local w,h=visual.slot(props.instance,420,190)
    local iid=props.instance and props.instance.iid
    local preview=type(iid)=="string" and string.sub(iid,1,8)=="preview-"
    local action=popouts and ui.action("view.open","calendar") or nil
    local time=ui.bind("bar.clock.text")
    if style=="seconds" then
        time=clock_with_seconds(ui.resolve_for_check(ui.bind("bar.clock.text")) or "",
            ui.resolve_for_check(ui.bind("bead.desktop.clock.seconds")) or "")
    end
    local visible_time=tostring(ui.resolve_for_check(time) or "")
    local iso=ui.resolve_for_check(ui.bind("bead.desktop.clock.date")) or ""
    local date_line,weekday,day=date_parts(iso)
    if style=="analog" or style=="analog-seconds" then
        -- Hour and minute hands ease once per minute (about 0.4 s of frames); a second
        -- hand, only when asked for, eases once per second.  Nothing animates between.
        local iid=tostring(iid or "analog")
        local minutes=absolute_minutes(iso,visible_time)
        local with_seconds=style=="analog-seconds"
        local function angle(key,target,duration,curve)
            if preview then return target end
            return ui.animate(key..iid,target,duration,curve)
        end
        local hour_angle=angle("analog-hour:",minutes/2,.4,"out-cubic")
        local minute_angle=angle("analog-minute:",minutes*6,.4,"out-cubic")
        local second_angle=0
        if with_seconds then
            local second=tonumber(string.match(ui.resolve_for_check(ui.bind("bead.desktop.clock.seconds")) or "","%d%d$")) or 0
            second_angle=angle("analog-second:",(minutes*60+second)*6,.3,"out-back")
        end
        local dial_size=math.min(w,h)-(preview and 0 or 16)
        local dial_left,dial_top=(w-dial_size)/2,(h-dial_size)/2
        -- The box hugs the hand, so a moving hand damages only its own pixels.
        local function hand(id,degrees,length,width,color)
            local radians=math.rad(degrees-90)
            local cx,cy=dial_left+dial_size/2,dial_top+dial_size/2
            local tx,ty=cx+math.cos(radians)*length*dial_size,cy+math.sin(radians)*length*dial_size
            local pad=width/2+1
            local left,top=math.min(cx,tx)-pad,math.min(cy,ty)-pad
            local box_w,box_h=math.abs(tx-cx)+2*pad,math.abs(ty-cy)+2*pad
            return ui.Polyline{id=id,position="absolute",left=left,top=top,width=box_w,height=box_h,
                points={{(cx-left)/box_w,(cy-top)/box_h},{(tx-left)/box_w,(ty-top)/box_h}},
                stroke_width=width,round_caps=true,color=color}
        end
        if preview then
            return ui.Box{id="clock-analog-preview",width=w,height=h,fill="transparent",
                ui.Box{id="dial-glass",position="absolute",left=dial_left,top=dial_top,width=dial_size,height=dial_size,
                    fill=ui.alpha("surfaceContainerHighest",.86),radius=dial_size/2,border_width=4,border_color="outlineVariant"},
                ui.Polyline{id="dial-tick-top",position="absolute",left=dial_left,top=dial_top,width=dial_size,height=dial_size,
                    points={{.5,.06},{.5,.17}},stroke_width=4,color="onSurfaceVariant"},
                ui.Polyline{id="dial-tick-right",position="absolute",left=dial_left,top=dial_top,width=dial_size,height=dial_size,
                    points={{.83,.5},{.94,.5}},stroke_width=4,color="onSurfaceVariant"},
                ui.Polyline{id="dial-tick-bottom",position="absolute",left=dial_left,top=dial_top,width=dial_size,height=dial_size,
                    points={{.5,.83},{.5,.94}},stroke_width=4,color="onSurfaceVariant"},
                ui.Polyline{id="dial-tick-left",position="absolute",left=dial_left,top=dial_top,width=dial_size,height=dial_size,
                    points={{.06,.5},{.17,.5}},stroke_width=4,color="onSurfaceVariant"},
                hand("hour-hand",hour_angle,.27,8,"onSurface"),
                hand("minute-hand",minute_angle,.42,5,"primaryVivid"),
                ui.Box{id="hand-pin",position="absolute",left=dial_left+dial_size/2-5,top=dial_top+dial_size/2-5,width=10,height=10,radius=5,fill="primaryVivid"}}
        end
        return ui.Box{id="clock-analog",width=w,height=h,fill="transparent",on_activate=action,
            ui.Box{id="dial-glass",position="absolute",left=dial_left,top=dial_top,width=dial_size,height=dial_size,
                fill=visual.glass_fill,radius=dial_size/2,border_width=1,border_color=visual.glass_border},
            ui.Image{id="dial-ticks",position="absolute",left=dial_left,top=dial_top,width=dial_size,height=dial_size,path="widgets/clock/assets/analog-ticks.themed.svg"},
            hand("hour-hand",hour_angle,.26,7,"onSurface"),
            hand("minute-hand",minute_angle,.37,4.5,"onSurface"),
            ui.Box{id="hand-pin",position="absolute",left=dial_left+dial_size/2-5,top=dial_top+dial_size/2-5,width=10,height=10,radius=5,fill="primaryVivid"},
            ui.Text{id="dial-date",position="absolute",left=dial_left,top=dial_top+dial_size*.72,width=dial_size,height=24,
                text=day and (string.upper(string.sub(weekday,1,3)).." "..day) or date_line,
                font_size=kit.tokens.text.body*4/3,color="onSurfaceVariant",text_align="center"},
            with_seconds and hand("second-hand",second_angle,.42,2,"primaryVivid") or nil}
    elseif style=="minimal" then
        local hour,minute=string.match(visible_time,"^(%d%d?):(%d%d)")
        local compact=h<=120
        local date_height=compact and 12 or 24
        local pad,gap=kit.tokens.spacing.md,compact and 0 or kit.tokens.spacing.xs
        -- The two digit rows and the date fill the slot; a row is 1.2 times its digits, or the glyphs are cut.
        local digit_height=compact and h*.4 or (h-2*pad-date_height-2*gap)/2
        local digit_size=compact and h*.28 or math.min(110,digit_height/1.2)
        local date_size=compact and kit.tokens.text.caption*4/3 or kit.tokens.text.body*4/3
        if preview then
            return ui.Box{id="clock-minimal-preview",width=w,height=h,align="center",justify="center",
                ui.Text{id="time",text=(hour or visible_time)..(minute and ":"..minute or ""),width="fill",height=math.min(h,100),
                    font_size=80,font_weight=visual.display_weight,family=visual.display_font,color="onSurface",text_align="center"}}
        end
        local tone=visual.tone(props.instance)
        return ui.Column{id="clock-minimal",width=w,height=h,padding=pad,justify="center",gap=gap,on_activate=action,
            fill=tone.scrim,radius=tone.scrim and visual.radius or nil,
            visual.display("hour",hour or visible_time,"fill",digit_height,digit_size,tone.ink,tone.shadow),
            visual.display("minute",minute or "","fill",digit_height,digit_size,"primary",tone.shadow),
            visual.shadow_text("date",weekday,"fill",date_height,date_size,tone.adapted and tone.secondary or "secondary",tone.shadow or false)}
    end
    local compact=h<=120
    local base_time_size=math.min(148,math.max(h,190)*.72)
    local base_date_size=kit.tokens.text.body*4/3
    local padding=kit.tokens.spacing.md
    local gap=kit.tokens.spacing.sm
    local rule_height=compact and 2 or 3
    local vertical_scale=math.min(1,h/math.max(1,2*padding+2*gap+rule_height))
    padding*=vertical_scale
    gap*=vertical_scale
    -- The face never outgrows its box (a clipped last digit otherwise): the size shrinks until the
    -- time, or all-zero digits so it does not change with the minute, fits. The measure is the
    -- regular weight, a hair wider than the 200 drawn.
    local face_width=math.max(ui.text_width(visible_time,visual.display_font,base_time_size),
        ui.text_width((string.gsub(visible_time,"%d","0")),visual.display_font,base_time_size))
    if face_width>w-2*padding then base_time_size*=(w-2*padding)/face_width end
    rule_height=math.min(rule_height,h*.04)
    local date_size=base_date_size
    local date_height=math.max(compact and 12 or 28,(date_size*1.2)+2)
    local required_height=2*padding+2*gap+rule_height+date_height+math.max(1,base_time_size*1.2+2)
    if required_height>h and props.instance and props.instance.slot then
        h=required_height
        -- The canvas's own copy grows with the clock; the Widgets app's layout document is read-only.
        if not table.isfrozen(props.instance.slot) then props.instance.slot.h=h end
    end
    local content_height=math.max(1,h-2*padding-2*gap-rule_height)
    local time_height=content_height-date_height
    local time_size=math.min(base_time_size,math.max(1,(time_height-2)/1.2))
    local tone=visual.tone(props.instance)
    return ui.Column{id="clock-desktop",width=w,height=h,padding=padding,fill=tone.scrim or "transparent",radius=tone.scrim and visual.radius or nil,justify="center",gap=gap,on_activate=action,
        visual.display("time",visible_time,"fill",time_height,time_size,tone.ink,tone.shadow),
        visual.shadow_text("date",date_line,"fill",date_height,date_size,tone.ink,tone.shadow or false),
        ui.Box{id="accent-rule",width=48,height=rule_height,fill="primaryVivid",radius=1.5}}
end
local function bar_style(title,style,preferred,requires)
    local descriptor={title=title,min_span=1,max_span=60,preferred_span=preferred,requires=requires,render=function(props,settings,data)
        props.form_style=style
        return bar(props,settings,data)
    end}
    -- Only the catalogue (widgets/editing) names the style: it describes every style, drawn or not.
    descriptor.reserve_width=function(_,catalogue_style) return reserve_clock(natural_content_width(style,catalogue_style~=nil)) end
    return descriptor
end
local function preferred_span(width)
    return math.ceil(reserve_clock(width)/32)
end
local function desktop_style(title,style,preferred,requires,preferred_height)
    return {title=title,min_span=1,max_span=1200,preferred_span=preferred,preferred_height=preferred_height or 190,requires=requires,render=function(props,settings,data)
        props.form_style=style
        return desktop(props,settings,data)
    end}
end
return {id="clock",title="Clock",icon="schedule",category="bar",data={topics={},actions={}},settings={},defaults={},budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="time",styles={
        time=bar_style("Time","time",preferred_span(time_max),nil),["time+date"]=bar_style("Time + date","time+date",preferred_span(date_content_max),{"bead.desktop.clock.date"}),
        seconds=bar_style("Seconds","seconds",preferred_span(seconds_max),{"bead.desktop.clock.seconds"}),
    }},desktop={default_style="digital",styles={
        time={title="Stored time",min_span=1,max_span=1200,preferred_span=220,preferred_height=92,hidden=true,render=function(p,s,d) p.form_style="digital"; return desktop(p,s,d) end},
        ["time+date"]={title="Stored time and date",min_span=1,max_span=1200,preferred_span=360,preferred_height=92,hidden=true,requires={"bead.desktop.clock.date"},render=function(p,s,d) p.form_style="digital"; return desktop(p,s,d) end},
        seconds={title="Stored seconds",min_span=1,max_span=1200,preferred_span=240,preferred_height=92,hidden=true,requires={"bead.desktop.clock.seconds"},render=function(p,s,d) p.form_style="seconds"; return desktop(p,s,d) end},
        digital=desktop_style("Digital","digital",420,{"bead.desktop.clock.date"},220),
        analog=desktop_style("Analog","analog",420,{"bead.desktop.clock.date"},300),
        ["analog-seconds"]=desktop_style("Analog with seconds","analog-seconds",420,{"bead.desktop.clock.seconds","bead.desktop.clock.date"},300),
        minimal=desktop_style("Minimal","minimal",420,{"bead.desktop.clock.date"}),
    }},panel={styles={calendar={view="calendar"}}}}
}
