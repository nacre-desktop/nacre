-- SPDX-License-Identifier: GPL-3.0-only
-- The panel apps' root (design D1: 1.2, 5 and Addendum B). The host gives `view.form` ("docked" or "window") and
-- `view.width`/`view.height`, the size the view must fit; 0 keeps the size its panel spec gives (docked today).
-- The view lays out at `p.width` x `p.height`, its minimum or more. A smaller given size shows that layout in a scroll
-- stage of the given size, scrolling on each overflowing axis (`view.stage.x`, `view.stage.y`); a larger one centres
-- it. Nothing is cropped and nothing is larger than the given size.
local ui=require("bead.ui")
local kit=require("bead.kit")
local function get(name) return ui.resolve_for_check(ui.bind(name)) end
local P={}
-- The given size on `axis` ("width" or "height"), or nil while the view keeps its spec size.
function P.given(axis)
    local v=get("view."..axis)
    return type(v)=="number" and v>0 and v or nil
end
-- What the panel lays its children out with; a stage hands it to the layout box.
local LAYOUT={"padding","padding_left","padding_right","padding_top","padding_bottom","gap","align","justify"}
-- `kit.Panel` for a panel app, with `p` at its layout size.
function P.Panel(p)
    -- A window is flush and square, with no rim or shadow (a Panel's default): the compositor draws its border (D1 section 5).
    if get("view.form")=="window" then p.radius,p.border_width,p.border_color,p.shadow=0,nil,nil,false end
    local w,h=P.given("width") or p.width,P.given("height") or p.height
    -- Within half a pixel is the layout's own size (an f32 metric such as the chat's width can miss it by 1e-5).
    if math.abs(w-p.width)<=.5 then w=p.width end
    if math.abs(h-p.height)<=.5 then h=p.height end
    if w==p.width and h==p.height then return kit.Panel(p) end
    -- The layout box has no id, so the children keep their ids (only a stage Scroll adds `stage-y.`/`stage-x.`).
    -- shortcut: a child of auto height grows in a Panel but not here; no panel app has one at its root, give it grow=1 if one does.
    local layout={width=p.width,height=p.height,shrink=0,gap=kit.tokens.spacing.sm}
    for _,key in LAYOUT do layout[key],p[key]=p[key] or layout[key],nil end
    local i=1
    while p[i]~=nil do layout[i],p[i]=p[i],nil i+=1 end
    local body=ui.Column(layout)
    -- x inside y, so the y stage's scrollbar stays at the window's edge; an x Scroll lays its content out as a row.
    if w<p.width then body=ui.Scroll{id="stage-x",axis="x",direction="row",scroll=ui.bind("view.stage.x"),width=w,height=p.height,shrink=0,body} end
    -- No overscan: no raster larger than the given size.
    -- shortcut: Bead sets no taffy overflow on a Scroll, so a nested Scroll's content (a long list) counts in a stage's
    -- limit and the stage scrolls past the layout into blank space; exact once Bead keeps a Scroll's extent inside it.
    if h<p.height then body=ui.Scroll{id="stage-y",scroll=ui.bind("view.stage.y"),overscan=0,width=w,height=h,align="center",body} end
    p.width,p.height,p.max_width,p.max_height,p.padding,p.align,p.justify=w,h,nil,nil,0,"center","center"
    p[1]=body
    return kit.Panel(p)
end
return P
