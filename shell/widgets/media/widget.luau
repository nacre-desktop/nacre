-- SPDX-License-Identifier: GPL-3.0-only
-- Media tile: the dashboard's now-playing data (Today's projection) on a lacquer tile: the cover
-- in a nacre rim with its colours poured under the face, title, artist, a strand of pearls for
-- the position and the transport around a pearl knob. Wide slots put the art on the left, tall ones on top.
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local measure=require("bead.widgets.measure")
local visual=require("../desktop-visuals")
local sp,tx,T=kit.tokens.spacing,kit.tokens.text,kit.tokens
local TITLE,BODY,CAPTION=tx.title*4/3,tx.body*4/3,tx.caption*4/3
local KNOB,HALO,SIDE=42,6,28
-- Label, title, artist, strand and transport, stacked sp.xs apart (the spacer is the sixth child).
local STACK=16+24+20+8+KNOB+2*HALO+5*sp.xs
local function bar(_props,_settings,_data)
    return ui.Row{id="media",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","music_note","media")}
end
local function desktop(props,_settings,_data)
    -- Required here, not at load: the bar loads this package but never draws its desktop form.
    local L=require("../media/look")
    local w,h=visual.slot(props.instance,360,180)
    local pad=sp.xl
    local iw,ih=math.max(0,w-2*pad),math.max(0,h-2*pad)
    local p=L.player()
    if not p.live then
        -- Nothing playing or no daemon: a glyph over the existing wording, no transport.
        local empty={
            ui.Text{id="track",text=measure.ellipsize(ui.tr("bead.dashboard.playback-unavailable"),iw/1.06,T.fonts.sans,BODY),
                width="fill",height=22,shrink=0,font_size=BODY,font_weight=600,text_align="center",color="onSurface"},
            ui.Text{id="artist",text=measure.ellipsize(ui.tr("bead.dashboard.playback-unavailable-detail"),iw,T.fonts.sans,CAPTION),
                width="fill",height=18,shrink=0,font_size=CAPTION,text_align="center",color="onSurfaceVariant"}}
        if ih>=32+22+18+2*sp.xs then
            table.insert(empty,1,ui.Text{id="glyph",text="music_off",width=32,height=32,shrink=0,family=T.fonts.icon,font_size=28,text_align="center",color="onSurfaceVariant"})
        end
        return L.lacquer("media-desktop",w,h,pad,{
            ui.Column{id="media-empty",width="fill",height="fill",gap=sp.xs,align="center",justify="center",table.unpack(empty)}})
    end
    local tall=h>w
    local size=math.floor(tall and math.min(iw,ih-STACK-sp.md) or math.min(ih,iw*.36))
    local cover
    if size>=56 then
        cover=ui.Box{id="art",width=size,height=size,shrink=0,radius=sp.lg,fill=ui.alpha("outline",.5),
            radial={L.wash("orientIce",.9,0,0,.8,.8),L.wash("orientRose",.9,1,1,.8,.8)},
            ui.Box{id="inset",position="absolute",left=1.5,top=1.5,width=size-3,height=size-3,radius=sp.lg-1.5,fill="surfaceContainerHigh",L.cover(p,size-3,sp.lg-1.5)}}
    end
    local text_w=(tall or not cover) and iw or iw-size-sp.xl
    local transport=2*SIDE+KNOB+2*HALO
    -- One line each: the title is measured at the regular weight, so its width leaves the semibold's extra.
    local text=ui.Column{id="media-text",width=text_w,height=(tall and cover) and math.min(ih,STACK) or "fill",shrink=0,gap=sp.xs,clip_children=true,
        L.kicker("kicker",p.kicker,text_w,"primary"),
        ui.Text{id="track",text=measure.ellipsize(ui.bind("dashboard.track"),text_w/1.06,T.fonts.sans,TITLE),width="fill",height=24,shrink=0,
            font_size=TITLE,font_weight=600,color="onSurface"},
        ui.Text{id="artist",text=measure.ellipsize(ui.bind("dashboard.track_detail"),text_w,T.fonts.sans,BODY),width="fill",height=20,shrink=0,
            font_size=BODY,color="onSurfaceVariant"},
        ui.Box{id="spacer",width="fill",grow=1},
        L.strand("progress",text_w,8,12),
        ui.Row{id="transport",width="fill",height=KNOB+2*HALO,shrink=0,align="center",
            ui.Text{id="clock",text=ui.bind("dashboard.metric"),width=math.max(0,text_w-transport),height=18,font_size=CAPTION,font_features="tnum",color="onSurfaceVariant"},
            L.transport(p,SIDE,KNOB,HALO)}}
    local layout=text
    if cover and tall then layout=ui.Column{id="media-layout",width="fill",height="fill",gap=sp.md,align="center",justify="center",cover,text}
    elseif cover then layout=ui.Row{id="media-layout",width="fill",height="fill",gap=sp.xl,align="center",cover,text} end
    -- The cover's colours pour into the lacquer: the art again, blurred, under the face.
    local backdrop=p.art and ui.Image{id="backdrop",position="absolute",left=1.5,top=1.5,icon="player-art",width=w-3,height=h-3,image_fit="cover",
        radius=visual.radius-1.5,blur=24,opacity=.6} or nil
    return L.lacquer("media-desktop",w,h,pad,{layout},"primary",backdrop)
end
return {id="media",title="Media",icon="music_note",category="media",
    data={topics={"dashboard.player"},actions={"dashboard.do"}},settings={},defaults={},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="tile",styles={tile={title="Tile",min_span=1,max_span=1200,preferred_span=360,preferred_height=180,render=desktop}}}}}
