-- SPDX-License-Identifier: GPL-3.0-only
-- Stack popout: the stack list first (current marked), then Rename / Create as compact action rows, laid out like the tray menu.
local ui=require("bead.ui")
local kit=require("bead.kit")
local T=kit.tokens
local function get(name) return ui.resolve_for_check(ui.bind(name)) end
local operation=get("stack.operation") or ""
local editing=operation~=""
local groups=get("bar.stacks") or {}
local current=get("bar.stack.current") or ""
local height_limit=get("bar.stack.height") or 260
local W,PAD,GAP,ROW=300,12,2,30
local INNER=W-2*PAD
local selected=nil
for _,group in ipairs(groups) do if group.id==current then selected=group;break end end
-- A default name ("Stack 2") has a number of its own; the row shows the stack's place, which Super+Ctrl+1 to 9 use.
local function default_name(name) return name==nil or string.match(string.lower(name),"^stack%s*%d+$")~=nil end
local function aria_of(group,i)
    return not default_name(group.name) and tostring(group.index or i).." "..group.name or ui.tr("bead.bar.stack-unnamed",{index=group.index or i})
end
-- A transparent action/stack row: text left, optional trailing glyph, optional caption line under the text.
local function row(id,text,action,arg,opts)
    opts=opts or {}
    local h=opts.caption and 46 or ROW
    local inner=INNER-16
    local number=opts.number and 24 or 0
    local col={ui.Text{id="label",text=text,width=inner-number-(opts.glyph and (opts.number and 20 or 24) or 0),height=22,font_size=T.text.body*4/3,color="onSurface"}}
    if opts.caption then col[#col+1]=ui.Text{id="caption",text=opts.caption,width=inner,height=16,font_size=T.text.caption*4/3,color="onSurfaceVariant"} end
    local line={id="content",width=inner,height=h-8,align="center",gap=opts.number and 0 or T.spacing.xs}
    if opts.number then line[#line+1]=ui.Text{id="number",text=opts.number,width=number,height=22,font_size=T.text.body*4/3,color="onSurfaceVariant"} end
    line[#line+1]=ui.Column(col)
    if opts.glyph then line[#line+1]=ui.Text{id="glyph",text=opts.glyph,family=T.fonts.icon,width=20,height=20,font_size=T.icons.medium*4/3,color="primary"} end
    local content=ui.Row(line)
    return kit.Button{id=id,width="fill",height=h,padding=4,padding_left=8,padding_right=8,fill=opts.selected and "surfaceContainerHigh" or "transparent",hover_fill=ui.alpha("onSurface",.06),
        aria_label=opts.aria or text,on_activate=ui.action(action,arg),content}
end
local body={}
-- Heights are tracked by hand: a built node does not expose its `height`.
local heights={}
local function add(node,h) body[#body+1]=node;heights[#heights+1]=h end
if editing then
    add(kit.TextInput{id="group-name",text=ui.bind("stack.draft"),placeholder=ui.tr("bead.bar.stack-name"),
        aria_label=ui.tr("bead.bar.stack-name"),on_activate=ui.action("stack.commit")},40)
    add(ui.Row{id="editor-actions",width="fill",height=40,shrink=0,gap=T.spacing.xs,align="center",justify="end",
        kit.Button{id="save-name",width=88,shrink=0,text=ui.tr("bead.bar.stack-save"),on_activate=ui.action("stack.commit")},
        kit.Button{id="cancel-name",width=88,shrink=0,text=ui.tr("bead.bar.stack-cancel"),on_activate=ui.action("stack.cancel")}},40)
else
    local desks={id="desks",width="fill",gap=GAP,scroll=ui.bind("stack.scroll")}
    for i,group in ipairs(groups) do
        desks[#desks+1]=row("group-"..tostring(group.id),default_name(group.name) and ui.tr("bead.bar.stack") or group.name,"stack.switch",group.id,
            {number=tostring(group.index or i),aria=aria_of(group,i),selected=group.id==current,glyph=group.id==current and "check" or nil})
    end
    local desks_height=math.min(height_limit,#groups*ROW+math.max(#groups-1,0)*GAP)
    desks.height=desks_height
    add(ui.Scroll(desks),desks_height)
    add(ui.Box{id="divider",width="fill",height=1,shrink=0,fill="outlineVariant"},1)
    if selected then
        -- The unnamed stack's hint lives on the row that fixes it.
        add(row("rename-"..tostring(current),ui.tr("bead.bar.stack-rename"),"stack.begin-rename",current,
            {caption=not selected.name and ui.tr("bead.bar.stack-name-required") or nil}),selected.name and ROW or 46)
    end
    add(row("create",ui.tr("bead.bar.stack-create"),"stack.begin-create"),ROW)
    if selected and selected.name then
        add(ui.Box{id="divider-wallpaper",width="fill",height=1,shrink=0,fill="outlineVariant"},1)
        for _,action in ipairs({
            {"wallpaper","bead.bar.stack-set-wallpaper","stack.wallpaper.set"},
            {"accent","bead.bar.stack-wallpaper-accent","stack.accent.use"},
            {"base-accent","bead.bar.stack-base-accent","stack.accent.clear"},
        }) do add(row("host-"..action[1],ui.tr(action[2]),action[3],current),ROW) end
        if get("bar.stack.wallpapers.enabled")~=true then
            add(ui.Text{id="wallpaper-setting-note",text=ui.tr("bead.bar.stack-wallpapers-disabled"),width=INNER,height=32,font_size=T.text.caption*4/3,color="onSurfaceVariant"},32)
        end
    end
end
local panel_height=2*PAD+(#heights-1)*GAP
for _,h in ipairs(heights) do panel_height+=h end
return kit.Panel{id="stack-switcher",edge=get("view.edge"),
    open=ui.bind("panel.open"),fade=false,reveal=true,
    width=W,height=panel_height,padding=PAD,gap=GAP,
    radius=T.radii.medium,fill="surface",
    table.unpack(body),
}
