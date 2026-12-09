-- SPDX-License-Identifier: GPL-3.0-only
-- Media strip: a full-width lacquer band along the desktop: cover, title, the position as a strand
-- of pearls, the clock and the transport. While the visualizer is live, 32 bars stand behind the
-- strand. It reads the media widget's data (one shared view and lease) and the spectrum stores.
local c=require("../context")
local ui,kit,t=c.ui,c.kit,c.t
local measure=require("bead.widgets.measure")
local sp,tx,T=kit.tokens.spacing,kit.tokens.text,kit.tokens
local visual=require("../desktop-visuals")
local BODY,CAPTION=tx.body*4/3,tx.caption*4/3
local BANDS=32
local OVERLAP=4 -- how far each bar half runs past the centre line; the behaviors' media.spectrum.px.N add the same
local function bar(_props,_settings,_data)
    return ui.Row{id="media-strip",height=t.status_height,radius=t.status_radius,padding=0,padding_left=t.status_padding,padding_right=t.status_padding,
        fill="transparent",align="center",justify="center",c.status_glyph("glyph","music_note","media")}
end
local function desktop(props,_settings,_data)
    -- Required here, not at load: the bar loads this package but never draws its desktop form.
    local L=require("../media/look")
    local w,h=visual.slot(props.instance,1440,88)
    local margin=math.min(sp.lg,h*.1)
    local bw,bh=math.max(0,w-2*margin),math.max(0,math.min(72,h-margin))
    local pad=sp.md
    local ih=math.max(0,bh-2*pad)
    local p=L.player()
    local band
    if not p.live then
        local words=ui.tr("bead.dashboard.playback-unavailable")
        band=L.lacquer("band",bw,bh,pad,{ui.Row{id="idle",width="fill",height="fill",gap=sp.sm,align="center",justify="center",
            ui.Text{id="glyph",text="music_off",width=24,height=24,family=T.fonts.icon,font_size=20,text_align="center",color="onSurfaceVariant"},
            ui.Text{id="track",text=words,width=math.ceil(ui.text_width(words,T.fonts.sans,BODY))+2,height=22,font_size=BODY,color="onSurfaceVariant"}}})
    else
        local KNOB,HALO,SIDE=math.max(0,math.min(40,ih-8)),4,32
        local text_w=math.min(300,bw*.2)
        local clock_w=math.ceil(ui.text_width("00:00 / 00:00",T.fonts.sans,CAPTION))+sp.xs
        local transport=2*SIDE+KNOB+2*HALO
        local wide=math.max(0,bw-2*pad-ih-text_w-clock_w-transport-4*sp.xl)
        -- Two absolute leaf boxes per band, one standing up from the strand's centre line (bottom=)
        -- and one hanging down from it (top=), each bound to the pixel store media.spectrum.px.N
        -- (declared in the behaviors, each OVERLAP past the centre so the two halves read as one capsule), so a frame patches their heights without a relayout (B0496).
        -- Not live, every level is 0 and nothing is drawn.
        local pitch=wide/BANDS
        local thick=math.clamp(pitch*.45,2,10)
        local bars={id="bars",position="absolute",left=0,top=0,width=wide,height=ih}
        for n=1,BANDS do
            local x=(n-1)*pitch+(pitch-thick)/2
            local half=ui.bind("media.spectrum.px."..n)
            table.insert(bars,ui.Box{id="band-"..n.."-up",position="absolute",left=x,bottom=ih/2-OVERLAP,width=thick,height=half,radius=thick/2,fill=ui.tint("primary","tertiary",.4)})
            table.insert(bars,ui.Box{id="band-"..n.."-down",position="absolute",left=x,top=ih/2-OVERLAP,width=thick,height=half,radius=thick/2,fill=ui.tint("primary","tertiary",.4)})
        end
        -- The unplayed dots step back while the bars are up; the played pearls stay as the position.
        local rest=ui.alpha("onSurface",ui.animated("media-strip.rest",ui.pick(ui.bind("media.spectrum.live"),0,.26),ui.motion.duration.fade,"out-cubic"))
        band=L.lacquer("band",bw,bh,pad,{ui.Row{id="strip-layout",width="fill",height="fill",gap=sp.xl,align="center",
            ui.Box{id="art",width=ih,height=ih,shrink=0,radius=sp.compact,fill="surfaceContainerHigh",L.cover(p,ih,sp.compact)},
            ui.Column{id="strip-text",width=text_w,height=ih,shrink=0,justify="center",clip_children=true,
                ui.Text{id="track",text=measure.ellipsize(ui.bind("dashboard.track"),text_w/1.06,T.fonts.sans,BODY),width="fill",height=22,shrink=0,font_size=BODY,font_weight=600,color="onSurface"},
                ui.Text{id="artist",text=measure.ellipsize(ui.bind("dashboard.track_detail"),text_w,T.fonts.sans,CAPTION),width="fill",height=18,shrink=0,font_size=CAPTION,color="onSurfaceVariant"}},
            ui.Box{id="position",width=wide,height=ih,shrink=0,ui.Row(bars),
                ui.Box{id="strand",position="absolute",left=0,top=(ih-10)/2,width=wide,height=10,L.strand("progress",wide,10,16,rest)}},
            ui.Text{id="clock",text=ui.bind("dashboard.metric"),width=clock_w,height=18,shrink=0,font_size=CAPTION,font_features="tnum",text_align="right",color="onSurfaceVariant"},
            ui.Row{id="transport",width=transport,height=ih,shrink=0,align="center",L.transport(p,SIDE,KNOB,HALO)}}},
            "primary",p.art and ui.Image{id="backdrop",position="absolute",left=1.5,top=1.5,icon="player-art",width=bw-3,height=bh-3,image_fit="cover",
                radius=visual.radius-1.5,blur=32,opacity=.6} or nil)
    end
    return ui.Row{id="media-strip-desktop",width=w,height=h,padding_left=margin,padding_right=margin,align="center",justify="center",band}
end
-- `visualizer` and `visualizer_hz` are read by the host (crate::widgets), which leases the spectrum.
return {id="media-strip",title="Media strip",icon="music_note",category="media",
    data={topics={"dashboard.player"},actions={"dashboard.do"}},settings={},defaults={visualizer=false,visualizer_hz=30},
    budget={fps_active=0,fps_idle=0,pause_on={"fullscreen","lock","battery_saver"}},
    forms={bar={default_style="icon",styles={icon={title="Icon",min_span=1,max_span=60,preferred_span=1,render=bar}}},
        desktop={default_style="strip",styles={strip={title="Strip",min_span=1,max_span=20000,preferred_span=1440,preferred_height=88,render=desktop}}}}}
