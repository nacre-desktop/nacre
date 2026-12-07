-- SPDX-License-Identifier: GPL-3.0-only
-- W0 placeholder: the dashboard's now-playing data as plain text; the final look replaces it.
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local visual=require("../desktop-visuals")
local sp,tx=kit.tokens.spacing,kit.tokens.text
local function bar(_props,_settings,_data)
    return ui.Row{id="media",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","music_note","media")}
end
local function desktop(props,_settings,_data)
    local w,h=visual.slot(props.instance,360,180)
    local state=ui.resolve_for_check(ui.bind("dashboard.state"))
    local live=state=="playing" or state=="paused" or state=="stopped"
    local control=ui.resolve_for_check(ui.bind("dashboard.control"))==true
    -- Controls exist only with a ready daemon and a capable player (never in previews or the ghost).
    local function button(id,glyph,label,op,can)
        local action=control and ui.resolve_for_check(ui.bind(can))==true and ui.action("dashboard.do",op) or nil
        return kit.Button{id=id,width=40,height=40,padding=0,radius=20,justify="center",align="center",fill="transparent",
            hover_fill=ui.alpha("onSurface",.08),aria_label=label,on_activate=action,activate_on_release=true,
            ui.Text{id="glyph",text=glyph,family="Material Symbols Rounded",font_size=24,width=24,height=24,text_align="center",
                color=action and visual.text or ui.alpha("onSurface",.35)}}
    end
    local art=ui.resolve_for_check(ui.bind("dashboard.art"))==true
    return visual.reference_glass("media-desktop",w,h,sp.lg,{
        ui.Row{id="media-layout",width="fill",height="fill",gap=sp.md,align="center",
            art and ui.Image{id="art",icon="player-art",width=72,height=72,aria_label=ui.tr("bead.dashboard.media-art")}
                or ui.Text{id="art",text="music_note",family="Material Symbols Rounded",width=72,height=72,font_size=40,text_align="center",color=visual.secondary},
            ui.Column{id="media-text",width=0,grow=1,height="fill",gap=sp.xs,justify="center",
                ui.Text{id="track",text=live and ui.bind("dashboard.track") or ui.tr("bead.dashboard.playback-unavailable"),
                    width="fill",height=24,font_size=tx.body*4/3,color=visual.text},
                ui.Text{id="artist",text=live and ui.bind("dashboard.track_detail") or ui.tr("bead.dashboard.playback-unavailable-detail"),
                    width="fill",height=20,font_size=tx.caption*4/3,color=visual.secondary},
                ui.Row{id="transport",width="fill",height=40,gap=sp.xs,
                    button("previous","skip_previous",ui.tr("bead.dashboard.media-previous"),"player.previous","dashboard.can_previous"),
                    button("toggle",state=="playing" and "pause" or "play_arrow",state=="playing" and ui.tr("bead.dashboard.pause") or ui.tr("bead.dashboard.media-play"),
                        "player.play_pause","dashboard.can_toggle"),
                    button("next","skip_next",ui.tr("bead.dashboard.media-next"),"player.next","dashboard.can_next")}}}})
end
return {id="media",title="Media",icon="music_note",category="media",
    data={topics={"dashboard.player"},actions={"dashboard.do"}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="placeholder",styles={placeholder={title="Placeholder",min_span=1,max_span=1200,preferred_span=360,preferred_height=180,render=desktop}}}}}
