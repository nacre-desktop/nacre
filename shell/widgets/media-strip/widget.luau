-- SPDX-License-Identifier: GPL-3.0-only
-- Media strip: full-width now-playing row on the desktop; placeholder render until the visual pass.
-- It reads the media widget's data (one shared view and lease).
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local sp,tx=kit.tokens.spacing,kit.tokens.text
local visual=require("../desktop-visuals")
local function bar(_props,_settings,_data)
    return ui.Row{id="media-strip",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","music_note","media")}
end
local function desktop(props,_settings,_data)
    local w,h=visual.slot(props.instance,1440,88)
    local state=ui.resolve_for_check(ui.bind("dashboard.state"))
    local live=state=="playing" or state=="paused" or state=="stopped"
    local track=live and ui.bind("dashboard.track") or ui.tr("bead.dashboard.playback-unavailable")
    local artist=live and ui.bind("dashboard.track_detail") or ui.tr("bead.dashboard.playback-unavailable-detail")
    return visual.reference_glass("media-strip-desktop",w,h,sp.lg,{
        ui.Row{id="media-strip-row",width="fill",height="fill",gap=sp.lg,align="center",
            ui.Text{id="track",text=track,height=24,shrink=0,font_size=tx.title*4/3,font_weight=600,color="onSurface"},
            ui.Text{id="artist",text=artist,height=20,grow=1,font_size=tx.body*4/3,color="onSurfaceVariant"}}})
end
return {id="media-strip",title="Media strip",icon="music_note",category="media",
    data={topics={"dashboard.player"},actions={"dashboard.do"}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="placeholder",styles={placeholder={title="Placeholder",min_span=1,max_span=20000,preferred_span=1440,preferred_height=88,render=desktop}}}}}
