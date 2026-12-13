-- SPDX-License-Identifier: GPL-3.0-only
-- A panel app's header in its window form (design D1 section 5): the app's title, the app's own strip (the
-- dashboard's pages, the control centre's status tools) and a Dock button whose glyph points at the app's home edge.
-- The button runs `view.dock`, which the host turns into `bead.panel dock <view>`. There is no close button: Super+Q
-- closes the window, as it does every window. The header is flush: no fill, rim or rule of its own.
local ui=require("bead.ui")
local kit=require("bead.kit")
local T=kit.tokens
local H={}
H.height=T.spacing.huge -- the Dock button: a 32 px circle, as the control centre's tools
local GLYPH=17*4/3
local TITLE=T.text.title*4/3
-- Material Symbols has these three; the top one is its dock_to_bottom flipped (assets/dock-to-top.themed.svg).
local ICON={right="dock_to_right",left="dock_to_left",bottom="dock_to_bottom"}
function H.title_width(text) return math.ceil(ui.text_width(text,T.fonts.sans,TITLE,600))+T.spacing.hairline end
local function dock(edge)
    local p={id="dock",width=H.height,height=H.height,padding=0,radius=T.radii.full,shrink=0,fill="transparent",
        hover_fill="surfaceContainerHighest",color="onSurface",aria_label=ui.tr("bead.panel.window-dock"),on_activate=ui.action("view.dock")}
    if ICON[edge] then
        p.text,p.font_size=ICON[edge],GLYPH
        return kit.IconButton(p)
    end
    p[1]=ui.Image{id="glyph",position="absolute",left=(H.height-GLYPH)/2,top=(H.height-GLYPH)/2,width=GLYPH,height=GLYPH,
        path="ui/components/assets/dock-to-top.themed.svg"}
    return kit.Button(p)
end
-- The docked app's Detach button (D1 section 6), the Dock button's counterpart: `view.detach` opens the app as its
-- window. A window (or a floating card) has none, nor has a docked app while Settings turns panel windows off
-- (`view.detachable`, the host's copy of `detachablePanels`).
function H.detachable()
    local function get(name) return ui.resolve_for_check(ui.bind(name)) end
    return get("view.form")~="window" and get("view.detached")~=true and get("view.detachable")~=false
end
function H.Detach()
    if not H.detachable() then return nil end
    return kit.IconButton{id="detach",text="open_in_new",font_size=GLYPH,width=H.height,height=H.height,padding=0,radius=T.radii.full,
        shrink=0,fill="transparent",hover_fill="surfaceContainerHighest",color="onSurface",
        aria_label=ui.tr("bead.panel.window-detach"),on_activate=ui.action("view.detach")}
end
-- p: `title`, `edge` (the app's home edge), optional `side` (the title and the Dock button each take this width, so
-- the children centre between them), the Row's own props (width, height, gap, position...), then the children.
function H.Header(p)
    local row={id="window-header",height=H.height,gap=T.spacing.sm,align="center",shrink=0}
    for key,value in p do
        if type(key)=="string" and key~="title" and key~="edge" and key~="side" then row[key]=value end
    end
    -- The title centres on the Dock button's line, also in a taller row (the dashboard's strip, with align="start").
    local width=p.side or H.title_width(p.title)
    row[1]=ui.Row{width=width,height=H.height,align="center",shrink=0,
        ui.Text{id="window-title",text=p.title,width=width,height=math.ceil(ui.text_line_height(T.fonts.sans,TITLE)),
            font_size=TITLE,font_weight=600,color="onSurface"}}
    for _,child in ipairs(p) do row[#row+1]=child end
    if #p==0 then row[#row+1]=ui.Box{id="space",grow=1,height=1} end
    -- With `side`, the button ends its slot (an anonymous Row adds nothing to the button's id).
    row[#row+1]=p.side and ui.Row{width=p.side,height=H.height,justify="end",shrink=0,dock(p.edge)} or dock(p.edge)
    return ui.Row(row)
end
return H
