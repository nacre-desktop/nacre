-- SPDX-License-Identifier: GPL-3.0-only
-- Media tile: the dashboard's now-playing data (Today's projection) as art, title, artist, a progress
-- line and the transport. Wide slots put the art on the left, tall ones on top.
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local measure=require("bead.widgets.measure")
local visual=require("../desktop-visuals")
local sp,tx,T=kit.tokens.spacing,kit.tokens.text,kit.tokens
local TITLE,BODY,CAPTION=tx.title*4/3,tx.body*4/3,tx.caption*4/3
local BIG,SMALL=sp.huge+sp.md,sp.huge+sp.xs
-- Title, artist, a small gap, progress line, clock and transport, stacked sp.xs apart.
local STACK=24+20+sp.sm+4+18+BIG+5*sp.xs
local function bar(_props,_settings,_data)
    return ui.Row{id="media",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","music_note","media")}
end
local function desktop(props,_settings,_data)
    local w,h=visual.slot(props.instance,360,180)
    local pad=sp.xl
    local iw,ih=math.max(0,w-2*pad),math.max(0,h-2*pad)
    local state=ui.resolve_for_check(ui.bind("dashboard.state"))
    local live=state=="playing" or state=="paused" or state=="stopped"
    local control=ui.resolve_for_check(ui.bind("dashboard.control"))==true
    local art=live and ui.resolve_for_check(ui.bind("dashboard.art"))==true
    -- Controls exist only with a ready daemon and a capable player (never in previews or the ghost).
    local function op(name,can) return control and ui.resolve_for_check(ui.bind(can))==true and ui.action("dashboard.do",name) or nil end
    local function button(id,glyph,label,action,size,primary)
        local fill=primary and (action and "primaryVivid" or ui.alpha("onSurface",.12)) or "transparent"
        return kit.IconButton{id=id,text=glyph,aria_label=label,width=size,height=size,padding=0,radius=T.radii.full,
            font_size=(primary and T.icons.xlarge or T.icons.large)*4/3,on_activate=action,activate_on_release=true,fill=fill,
            hover_fill=action and (primary and ui.tint("primaryVivid","onSurface",.08) or ui.alpha("onSurface",.08)) or fill,
            color=action and (primary and "onPrimaryVivid" or "onSurface") or ui.alpha("onSurface",.38)}
    end
    if not live then
        -- Nothing playing or no daemon: the glyph in an accent disc over the existing wording, no transport.
        local empty={
            ui.Text{id="track",text=measure.ellipsize(ui.tr("bead.dashboard.playback-unavailable"),iw/1.06,T.fonts.sans,BODY),
                width="fill",height=22,shrink=0,font_size=BODY,font_weight=600,text_align="center",color="onSurface"},
            ui.Text{id="artist",text=measure.ellipsize(ui.tr("bead.dashboard.playback-unavailable-detail"),iw,T.fonts.sans,CAPTION),
                width="fill",height=18,shrink=0,font_size=CAPTION,text_align="center",color="onSurfaceVariant"}}
        if ih>=56+22+18+2*sp.xs then
            table.insert(empty,1,ui.Box{id="disc",width=56,height=56,shrink=0,radius=28,fill="primaryContainer",
                ui.Text{id="glyph",position="absolute",left=14,top=14,width=28,height=28,text="music_note",family=T.fonts.icon,
                    font_size=28,text_align="center",color="onPrimaryContainer"}})
        end
        return visual.reference_glass("media-desktop",w,h,pad,{
            ui.Column{id="media-empty",width="fill",height="fill",gap=sp.xs,align="center",justify="center",table.unpack(empty)}})
    end
    local tall=h>w
    local size=math.floor(tall and math.min(iw,ih-STACK-sp.md) or math.min(ih,iw*.42))
    local cover
    if size>=56 then
        local glyph=math.floor(size*.36)
        cover=ui.Box{id="art",width=size,height=size,shrink=0,radius=sp.lg,fill="surfaceContainerHigh",
            art and ui.Image{id="image",position="absolute",left=0,top=0,icon="player-art",width=size,height=size,image_fit="cover",
                radius=sp.lg,aria_label=ui.tr("bead.dashboard.media-art")}
                or ui.Text{id="glyph",position="absolute",left=(size-glyph)/2,top=(size-glyph)/2,width=glyph,height=glyph,text="music_note",
                    family=T.fonts.icon,font_size=glyph,text_align="center",color="onSurfaceVariant"}}
    end
    local text_w=(tall or not cover) and iw or iw-size-sp.lg
    -- One line each: the title is measured at the regular weight, so its width leaves the semibold's extra.
    local text=ui.Column{id="media-text",width=text_w,height=(tall and cover) and math.min(ih,STACK) or "fill",shrink=0,gap=sp.xs,clip_children=true,
        ui.Text{id="track",text=measure.ellipsize(ui.bind("dashboard.track"),text_w/1.06,T.fonts.sans,TITLE),width="fill",height=24,shrink=0,
            font_size=TITLE,font_weight=600,color="onSurface"},
        ui.Text{id="artist",text=measure.ellipsize(ui.bind("dashboard.track_detail"),text_w,T.fonts.sans,BODY),width="fill",height=20,shrink=0,
            font_size=BODY,color="onSurfaceVariant"},
        ui.Box{id="spacer",width="fill",grow=1},
        -- The played part's grow is the bound fraction: a grow sum under 1 takes only that share of the free
        -- space (CSS flexbox), so a playing track's position re-lays out the line with no Luau run.
        ui.Row{id="progress",width="fill",height=4,shrink=0,radius=2,fill=ui.alpha("onSurface",.12),
            ui.Box{id="played",width=0,height=4,grow=ui.bind("dashboard.progress"),radius=2,fill="primaryVivid"}},
        ui.Text{id="clock",text=ui.bind("dashboard.metric"),width="fill",height=18,shrink=0,font_size=CAPTION,color="onSurfaceVariant"},
        ui.Row{id="transport",width="fill",height=BIG,shrink=0,gap=sp.sm,align="center",justify="center",
            button("previous","skip_previous",ui.tr("bead.dashboard.media-previous"),op("player.previous","dashboard.can_previous"),SMALL),
            button("toggle",state=="playing" and "pause" or "play_arrow",state=="playing" and ui.tr("bead.dashboard.pause") or ui.tr("bead.dashboard.media-play"),
                op("player.play_pause","dashboard.can_toggle"),BIG,true),
            button("next","skip_next",ui.tr("bead.dashboard.media-next"),op("player.next","dashboard.can_next"),SMALL)}}
    local layout=text
    if cover and tall then layout=ui.Column{id="media-layout",width="fill",height="fill",gap=sp.md,align="center",justify="center",cover,text}
    elseif cover then layout=ui.Row{id="media-layout",width="fill",height="fill",gap=sp.lg,align="center",cover,text} end
    return visual.reference_glass("media-desktop",w,h,pad,{layout})
end
return {id="media",title="Media",icon="music_note",category="media",
    data={topics={"dashboard.player"},actions={"dashboard.do"}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="tile",styles={tile={title="Tile",min_span=1,max_span=1200,preferred_span=360,preferred_height=180,render=desktop}}}}}
