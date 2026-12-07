-- SPDX-License-Identifier: GPL-3.0-only
-- Desktop weather tile: the Weather page's reading on a primaryContainer tile, the next days beside it when they fit.
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local measure=require("bead.widgets.measure")
local visual=require("../desktop-visuals")
local sp,tx=kit.tokens.spacing,kit.tokens.text
local weekdays={"bead.common.weekday-short-sun","bead.common.weekday-short-mon","bead.common.weekday-short-tue","bead.common.weekday-short-wed","bead.common.weekday-short-thu","bead.common.weekday-short-fri","bead.common.weekday-short-sat"}
local function bar(_props,_settings,_data)
    return ui.Row{id="weather",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","partly_cloudy_day","weather")}
end
local function get(key) return ui.resolve_for_check(ui.bind("dashboard.weather."..key)) end
-- The short weekday of an ISO date (Sakamoto), else the label as given.
local function weekday(date)
    local y,m,d=string.match(tostring(date or ""),"^(%d%d%d%d)%-(%d%d)%-(%d%d)$")
    if not y then return tostring(date or "") end
    y,m,d=tonumber(y),tonumber(m),tonumber(d)
    if m<1 or m>12 then return date end
    if m<3 then y-=1 end
    return ui.tr(weekdays[(y+math.floor(y/4)-math.floor(y/100)+math.floor(y/400)+({0,3,2,5,0,3,5,1,4,6,2,4})[m]+d)%7+1])
end
local function line(id,text,width,size,color)
    return ui.Text{id=id,text=measure.ellipsize(text,width,nil,size),width=width,height=math.ceil(size*1.35),font_size=size,color=color}
end
local function desktop(props,_settings,_data)
    local w,h=visual.slot(props.instance,360,180)
    local tone=visual.tone(props.instance)
    local ink,muted="onPrimaryContainer",ui.alpha("onPrimaryContainer",.72)
    local body,caption=tx.body*4/3,tx.caption*4/3
    local pad=math.min(sp.xxl,h*.13)
    local inner_w,inner_h=w-2*pad,h-2*pad
    -- No location, no daemon, a failed fetch or a stale snapshot all read as one calm placeholder.
    local ready=get("ready")==true and get("stale")~=true
    local content
    if not ready then
        content={ui.Column{id="weather-layout",width="fill",height="fill",gap=sp.xs,align="center",justify="center",
            ui.Text{id="glyph",text="cloud_off",width="fill",height=kit.tokens.icons.xlarge*2,family=kit.tokens.fonts.icon,
                font_size=kit.tokens.icons.xlarge*4/3,text_align="center",color=muted},
            ui.Text{id="unavailable",text=ui.tr("bead.dashboard.weather-unavailable"),width="fill",height=math.ceil(body*1.35),font_size=body,text_align="center",color=ink},
            ui.Text{id="hint",text=ui.tr("bead.settings.weather-city-hint"),width="fill",height=math.ceil(caption*1.35),font_size=caption,text_align="center",color=muted}}}
    else
        -- Required here, not at load: the bar loads this package but never draws its desktop
        -- form, and keeps ui/ modules out of its bundle.
        local glyph=require("../../ui/components/weather-glyph")
        local days=get("secondary") or {}
        -- The next days (the first is today) beside the reading, only when the tile has room for them.
        local outlook=w>=300 and inner_h>=84 and #days>1
        local main_w=outlook and math.floor(inner_w*.56) or inner_w
        local metric=tostring(get("metric") or "")
        local size=math.clamp((inner_h-2*math.ceil(body*1.35))/1.25,20,72)
        -- The condition glyph (one em) and the temperature share a row and shrink together to fit it.
        local per_px=1+ui.text_width(metric,visual.display_font,size,visual.display_weight)/size
        if size*per_px+sp.sm>main_w then size=(main_w-sp.sm)/per_px end
        content={ui.Column{id="reading",width=main_w,height="fill",justify="center",
            ui.Row{id="now",width=main_w,height=math.ceil(size*1.2),align="center",gap=sp.sm,
                ui.Text{id="glyph",text=glyph(get("code")),width=math.ceil(size),height=math.ceil(size),family=kit.tokens.fonts.icon,
                    font_size=size,text_align="center",color="primary"},
                visual.display("temperature",metric,main_w-math.ceil(size)-sp.sm,math.ceil(size*1.2),size,ink)},
            line("summary",get("summary"),main_w,body,ink),
            line("place",get("heading"),main_w,caption,muted)}}
        if outlook then
            local rows={}
            local row_h=math.min(30,inner_h/3)
            -- One width per column across the rows, so the highs and lows line up.
            local high_w,low_w=0,0
            for index=2,math.min(#days,4) do
                high_w=math.max(high_w,math.ceil(ui.text_width(tostring(days[index].high_text or ""),visual.body_font,body)))
                low_w=math.max(low_w,math.ceil(ui.text_width(tostring(days[index].low_text or ""),visual.body_font,body)))
            end
            for index=2,math.min(#days,4) do
                local day=days[index]
                table.insert(rows,ui.Row{id="day-"..index,width="fill",height=row_h,align="center",gap=sp.sm,
                    ui.Text{id="name",text=weekday(day.label),width=0,grow=1,height=math.ceil(caption*1.35),font_size=caption,color=muted},
                    ui.Text{id="high",text=tostring(day.high_text or ""),width=high_w,height=math.ceil(body*1.35),font_size=body,text_align="right",color=ink},
                    ui.Text{id="low",text=tostring(day.low_text or ""),width=low_w,height=math.ceil(body*1.35),font_size=body,text_align="right",color=muted}})
            end
            table.insert(content,ui.Box{id="divider",width=1,height=inner_h*.7,fill=ui.alpha("onPrimaryContainer",.14)})
            table.insert(content,ui.Column{id="outlook",width=0,grow=1,height="fill",justify="center",table.unpack(rows)})
        end
    end
    -- Over a wallpaper the palette's ink does not read on, the tile closes up so its own text still does.
    local tile={id="weather-desktop",width=w,height=h,padding=pad,gap=sp.lg,align="center",radius=visual.radius,
        fill=ui.alpha("primaryContainer",tone.ink=="onSurface" and not tone.scrim and .8 or .94),
        border_width=1,border_color=ui.alpha("outlineVariant",.35)}
    for _,child in content do table.insert(tile,child) end
    return ui.Row(tile)
end
return {id="weather",title="Weather",icon="partly_cloudy_day",category="desktop",
    data={topics={"dashboard.weather"},actions={}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="tile",styles={tile={title="Tile",min_span=1,max_span=1200,preferred_span=360,preferred_height=180,render=desktop}}}}}
