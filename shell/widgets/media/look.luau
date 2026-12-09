-- SPDX-License-Identifier: GPL-3.0-only
-- The desktop tiles' shared look: lacquer faces in a nacre rim, and the bar's pearl as play knob,
-- today's date, ring clasps and the progress strand. Required from the desktop renders only,
-- never at package load, so the bar bundle does not pull it in.
local c=require("../context")
local ui,kit=c.ui,c.kit
local pearl=require("../../bar/pearl")
local visual=require("../desktop-visuals")
local T=kit.tokens
local L={}
-- The pearl, rim and sheen follow the wallpaper: accent roles, never the fixed orient inlay colours.
local PEARL=ui.tint("primary",{255,255,255,255},.55)
local PEARL_LAYERS=pearl.tinted("primary","tertiary")

local function wash(role,alpha,cx,cy,rx,ry)
    return {cx=cx,cy=cy,rx=rx,ry=ry,stops={{0,ui.alpha(role,alpha)},{1,ui.alpha(role,0)}}}
end
L.wash=wash
-- A small semibold label above or below a reading.
function L.kicker(id,text,width,color,align)
    local size=T.text.caption*4/3*.86
    return ui.Text{id=id,text=text,width=width,height=math.ceil(size*1.4),shrink=0,font_size=size,font_weight=600,color=color,text_align=align}
end
-- A lacquer face inside a 1.5 px nacre rim (the pearl recipe's mint, rose, ice and lilac at the
-- corners). `backdrop` goes under the face's fill (blurred cover art).
function L.lacquer(id,w,h,pad,children,accent,backdrop)
    local r=visual.radius
    local face={id="face",position="absolute",left=1.5,top=1.5,width=w-3,height=h-3,padding=pad-1.5,radius=r-1.5,
        fill=ui.alpha(ui.tint("surfaceContainer","primaryContainer",.55),backdrop and .66 or .84),
        radial={wash(PEARL,.10,.05,-.15,.8,.9),wash(accent or "primary",.20,1,1.15,.7,.9)}}
    for _,child in children do table.insert(face,child) end
    return ui.Box{id=id,width=w,height=h,radius=r,fill=ui.alpha("outline",.38),shadow={blur=18,dy=8,alpha=.4},
        radial={wash(PEARL,.95,0,0,.7,.7),wash("tertiary",.8,1,0,.55,.55),wash("secondary",.9,0,1,.65,.65),wash("primary",.95,1,1,.7,.7)},
        table.unpack(backdrop and {backdrop,ui.Box(face)} or {ui.Box(face)})}
end
-- The small drop shadow keeps a pearl readable on a light face.
function L.pearl_dot(id,left,top,size)
    return ui.Box{id=id,position="absolute",left=left,top=top,width=size,height=size,radius=size/2,fill=PEARL,shadow={blur=2,dy=1,alpha=.4},radial=PEARL_LAYERS}
end
-- The play knob: a pearl in a soft accent halo.
function L.pearl_knob(id,glyph,label,action,size,halo)
    local live=action~=nil
    return ui.Box{id=id.."-halo",width=size+2*halo,height=size+2*halo,shrink=0,
        radial=live and {{cx=.5,cy=.5,rx=.5,ry=.5,stops={{0,ui.alpha("primary",.60)},{.5,ui.alpha("primary",.30)},{1,ui.alpha("primary",0)}}}} or nil,
        kit.IconButton{id=id,position="absolute",left=halo,top=halo,text=glyph,aria_label=label,width=size,height=size,padding=0,radius=T.radii.full,
            font_size=size*.56,on_activate=action,activate_on_release=true,fill=live and PEARL or ui.alpha("onSurface",.12),
            hover_fill=live and ui.tint(PEARL,{255,255,255,255},.4) or ui.alpha("onSurface",.12),radial=live and PEARL_LAYERS or nil,shadow=live and {blur=4,dy=2,alpha=.45} or nil,
            color=live and ui.alpha("shadow",.78) or ui.alpha("onSurface",.38)}}
end
function L.icon_button(id,glyph,label,action,size)
    return kit.IconButton{id=id,text=glyph,aria_label=label,width=size,height=size,padding=0,radius=T.radii.full,shrink=0,
        font_size=size*.6,on_activate=action,activate_on_release=true,fill="transparent",
        hover_fill=action and ui.alpha("onSurface",.12) or "transparent",color=action and "onSurface" or ui.alpha("onSurface",.38)}
end
-- Progress as a strand of pearls on a 2 px thread. The lit thread and the clip over the pearls
-- grow by the bound fraction (a grow sum under 1 takes only that share), so a position tick
-- re-lays out two boxes and runs no Luau. `rest` is the unplayed dots' colour.
function L.strand(id,width,bead,pitch,rest)
    local count=math.max(2,math.floor(width/pitch))
    -- The beads span the thread end to end.
    pitch=(width-bead)/(count-1)
    local dot=math.max(2,bead*.4)
    local dim={id="rest",position="absolute",left=0,top=0,width=width,height=bead}
    local lit={id="lit",position="absolute",left=0,top=0,width=width,height=bead}
    for i=1,count do
        local left=(i-1)*pitch
        table.insert(dim,ui.Box{id="d"..i,position="absolute",left=left+(bead-dot)/2,top=(bead-dot)/2,width=dot,height=dot,radius=dot/2,fill=rest or ui.alpha("onSurface",.26)})
        -- Flat beads: a full pearl recipe on every bead made the Widgets app's markup too large.
        table.insert(lit,ui.Box{id="p"..i,position="absolute",left=left,top=0,width=bead,height=bead,radius=bead/2,fill=PEARL,border_width=1,border_color=ui.alpha("shadow",.28)})
    end
    return ui.Box{id=id,width=width,height=bead,shrink=0,
        ui.Row{id="thread",position="absolute",left=0,top=bead/2-1,width=width,height=2,radius=1,fill=ui.alpha("onSurface",.10),
            ui.Box{id="thread-played",width=0,height=2,grow=ui.bind("dashboard.progress"),radius=1,fill=ui.alpha("primary",.7)}},
        ui.Box(dim),
        ui.Row{id="fill",position="absolute",left=0,top=0,width=width,height=bead,
            ui.Box{id="played",width=0,height=bead,grow=ui.bind("dashboard.progress"),clip_children=true,ui.Box(lit)}}}
end
-- What the media tile and the strip read: the state, the transport actions and the labels.
function L.player()
    local state=ui.resolve_for_check(ui.bind("dashboard.state"))
    local control=ui.resolve_for_check(ui.bind("dashboard.control"))==true
    local live=state=="playing" or state=="paused" or state=="stopped"
    -- Controls exist only with a ready daemon and a capable player (never in previews or the ghost).
    local function op(name,can) return control and ui.resolve_for_check(ui.bind(can))==true and ui.action("dashboard.do",name) or nil end
    local playing=state=="playing"
    return {live=live,art=live and ui.resolve_for_check(ui.bind("dashboard.art"))==true,
        previous=op("player.previous","dashboard.can_previous"),toggle=op("player.play_pause","dashboard.can_toggle"),next=op("player.next","dashboard.can_next"),
        toggle_glyph=playing and "pause" or "play_arrow",toggle_label=playing and ui.tr("bead.dashboard.pause") or ui.tr("bead.dashboard.media-play"),
        kicker=playing and ui.tr("bead.widgets.media-now-playing") or ui.tr("bead.widgets.media-paused")}
end
-- The cover, or a note glyph without one, as the child of a `size` square.
function L.cover(p,size,radius)
    local glyph=math.floor(size*.36)
    return p.art and ui.Image{id="image",position="absolute",left=0,top=0,icon="player-art",width=size,height=size,image_fit="cover",radius=radius,
            aria_label=ui.tr("bead.dashboard.media-art")}
        or ui.Text{id="glyph",position="absolute",left=(size-glyph)/2,top=(size-glyph)/2,width=glyph,height=glyph,text="music_note",
            family=T.fonts.icon,font_size=glyph,text_align="center",color="onSurfaceVariant"}
end
-- The three transport buttons around the pearl knob, `2*side+knob+2*halo` wide.
function L.transport(p,side,knob,halo)
    return L.icon_button("previous","skip_previous",ui.tr("bead.dashboard.media-previous"),p.previous,side),
        L.pearl_knob("toggle",p.toggle_glyph,p.toggle_label,p.toggle,knob,halo),
        L.icon_button("next","skip_next",ui.tr("bead.dashboard.media-next"),p.next,side)
end
return L
