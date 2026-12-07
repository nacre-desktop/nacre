-- SPDX-License-Identifier: GPL-3.0-only
-- W0 placeholder: the Weather page's reading as plain text; the final look replaces it.
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local visual=require("../desktop-visuals")
local sp,tx=kit.tokens.spacing,kit.tokens.text
local function bar(_props,_settings,_data)
    return ui.Row{id="weather",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","partly_cloudy_day","weather")}
end
local function line(id,text,height,size,color)
    return ui.Text{id=id,text=text,width="fill",height=height,font_size=size,color=color}
end
local function desktop(props,_settings,_data)
    local w,h=visual.slot(props.instance,320,180)
    -- No location, no daemon, a failed fetch or a stale snapshot all read as one calm placeholder.
    local ready=ui.resolve_for_check(ui.bind("dashboard.weather.ready"))==true
        and ui.resolve_for_check(ui.bind("dashboard.weather.stale"))~=true
    local lines=ready and {
        line("temperature",ui.bind("dashboard.weather.metric"),48,40,visual.text),
        line("summary",ui.bind("dashboard.weather.summary"),22,tx.body*4/3,visual.text),
        line("place",ui.bind("dashboard.weather.heading"),20,tx.caption*4/3,visual.secondary),
    } or {
        line("unavailable",ui.tr("bead.dashboard.weather-unavailable"),24,tx.body*4/3,visual.text),
        line("hint",ui.tr("bead.settings.weather-city-hint"),20,tx.caption*4/3,visual.secondary),
    }
    return visual.reference_glass("weather-desktop",w,h,sp.lg,{
        ui.Column{id="weather-layout",width="fill",height="fill",gap=sp.xs,justify="center",table.unpack(lines)}})
end
return {id="weather",title="Weather",icon="partly_cloudy_day",category="desktop",
    data={topics={"dashboard.weather"},actions={}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="placeholder",styles={placeholder={title="Placeholder",min_span=1,max_span=1200,preferred_span=320,preferred_height=180,render=desktop}}}}}
