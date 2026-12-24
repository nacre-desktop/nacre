-- SPDX-License-Identifier: GPL-3.0-only
-- Settings window: sidebar (search and pages) and a scrolling list of form rows. The rows are
-- plain data from the adapter; this file only maps a row kind to a kit component.
local ui=require("bead.ui")
local kit=require("bead.kit")
local segment=require("../widgets/segment")(ui,kit)
local Lines=require("../ui/components/text-lines")
local sp=kit.tokens.spacing
local tx=kit.tokens.text
local writable=ui.resolve_for_check(ui.bind("settings.writable"))
local searching=ui.resolve_for_check(ui.bind("settings.searching"))
local opened=ui.resolve_for_check(ui.bind("settings.select"))
local back=ui.resolve_for_check(ui.bind("settings.back")) or ""
local title=ui.resolve_for_check(ui.bind("settings.title")) or ""
local function act(arg) return ui.action("settings.do",arg) end
local function preview_clip(w,h)
    local radius=math.min(kit.tokens.radii.medium,w/2,h/2)
    local rx=radius/math.max(1,w)
    local ry=radius/math.max(1,h)
    local points={}
    for corner,center in ipairs{{1-rx,ry},{1-rx,1-ry},{rx,1-ry},{rx,ry}} do
        for step=0,7 do
            local angle=(corner-2)*math.pi/2+step*math.pi/14
            points[#points+1]={math.clamp(center[1]+rx*math.cos(angle),0,1),math.clamp(center[2]+ry*math.sin(angle),0,1)}
        end
    end
    return points
end
-- B0067: the QML rail. Width huge*7+xl, group captions huge+hairline tall, items huge+compact tall with a caption-size
-- label and an accent wash on the current page (SettingsView.qml).
local RAIL=sp.huge*7+sp.xl
local WINDOW_HEIGHT=ui.resolve_for_check(ui.bind("bead.viewport.height"))
-- The page column: the window less the gutters and the rail.
local PAGE=(ui.resolve_for_check(ui.bind("bead.viewport.width")) or ui.resolve_for_check(ui.bind("window.width")))-2*sp.lg-RAIL-sp.xxl
local CAPTION=tx.caption*4/3
-- A help line (the grey text under a setting) `width` wide. The renderer wraps a Text at its box and drops what
-- falls below it, so a line that does not fit one row is measured lines (text-lines) and its row grows.
local function fits(text,width,size) return ui.text_width(text,"IBM Plex Sans",size or CAPTION)<=width*.98 end
local function help(id,text,width,line,size)
    width=math.max(sp.huge,width) -- a glyph fits, so every measured line takes some text
    if fits(text,width,size) then
        return ui.Text{id=id,text=text,visible=text~="",height=line or 16,font_size=size or CAPTION,color="onSurfaceVariant"}
    end
    return Lines{id=id,text=text,width=width,line_height=line or 16,font_size=size or CAPTION,color="onSurfaceVariant"}
end
-- The width a control takes in its row: its own, or a Row's children, gaps and padding.
local function extent(node)
    local p=node.props
    if type(p.width)=="number" then return p.width end
    if node.kind~="row" then return 0 end
    local w=(p.padding_left or p.padding or 0)+(p.padding_right or p.padding or 0)+(p.gap or 0)*math.max(0,#node.children-1)
    for _,child in ipairs(node.children) do w=w+extent(child) end
    return w
end
-- A form row (a `labels` column of label and description beside its controls) `width` wide: a description too long
-- for the column wraps there and the row grows, or goes under the row when the column is too narrow.
-- shortcut: this reaches into kit.FormRow's tree; drop it when the kit's rows wrap.
local function wrap(row,width)
    local p=row.props
    local labels,w=nil,width-(p.padding_left or 0)-(p.padding_right or 0)
    for _,child in ipairs(row.children) do
        if child.props.id=="labels" then labels=child else w=w-extent(child)-(p.gap or 0) end
    end
    -- A row of another shape (a later kit) stays as it is.
    if not labels or not labels.children[2] then return row end
    local text=labels.children[2].props.text
    if type(text)~="string" or text=="" or (w>=sp.huge*4 and fits(text,w)) then return row end
    if w<sp.huge*4 then
        -- The controls leave too narrow a column (a small window): the description goes under the row, as wide.
        labels.children[2].props.visible=false
        return ui.Column{id="stacked",width="fill",shrink=0,row,ui.Row{id="under",width="fill",shrink=0,
            padding_left=p.padding_left,padding_bottom=sp.sm,help("description",text,width-(p.padding_left or 0)-(p.padding_right or 0))}}
    end
    labels.children[2]=help("description",text,w)
    labels.children[2].props.width=w -- the column holds the lines' width
    local h,n=2*sp.sm,0
    for _,child in ipairs(labels.children) do
        if child.props.visible~=false then h,n=h+child.props.height,n+1 end
    end
    p.height=math.max(p.height or 0,h+(labels.props.gap or 0)*(n-1))
    return row
end
local function nav(item)
    if item.kind=="group" then
        return ui.Text{id="group",text=item.label,height=sp.huge+sp.hairline,padding_left=sp.md,padding_top=sp.md,font_size=tx.caption*4/3,color="onSurfaceVariant"}
    end
    return ui.Button{id="page",width="fill",height=sp.huge+sp.compact,radius=kit.tokens.radii.small,padding=0,color="onSurface",
        selected=item.selected,fill="transparent",selected_fill=ui.alpha("primaryVivid",.18),
        hover_fill=ui.alpha("onSurface",.06),aria_label=item.label,on_activate=act("page:"..item.id),
        ui.Row{grow=1,gap=sp.compact,align="center",padding_left=sp.md,
            ui.Text{id="icon",text=item.icon,family="Material Symbols Rounded",font_size=kit.tokens.icons.large*4/3,width=24,height=28},
            ui.Text{id="label",text=item.label,font_size=tx.caption*4/3,grow=1,height=18}}}
end
local row
-- Sub-pages only (A1): "<- Parent / This page". Back goes to the parent or to the page that opened this one.
local function crumb()
    local size=tx.caption*4/3
    local glyph=kit.tokens.icons.medium*4/3
    local label_w=math.ceil(ui.text_width(back,"IBM Plex Sans",size))+sp.hairline
    return ui.Row{id="crumb",visible=back~="",width="fill",height=24,shrink=0,align="center",gap=sp.xs,
        ui.Button{id="back",width=glyph+sp.xs+label_w+sp.sm,height=24,shrink=0,padding=0,radius=kit.tokens.radii.small,fill="transparent",
            hover_fill=ui.alpha("onSurface",.06),aria_label=ui.tr("bead.settings.back",{page=back}),on_activate=act("back"),
            ui.Row{height="fill",align="center",gap=sp.xs,
                ui.Text{id="arrow",text="arrow_back",family="Material Symbols Rounded",width=glyph,height=glyph,shrink=0,font_size=glyph,color="primary"},
                ui.Text{id="parent",text=back,width=label_w,shrink=0,height=18,font_size=size,color="primary"}}},
        ui.Text{id="here",text="/ "..title,grow=1,height=18,font_size=size,color="onSurfaceVariant"}}
end
local function section(item)
    local padding=item.id=="section:wallpaper.scene" and sp.md or sp.xl
    local inner=PAGE-2*padding
    local children={id="section",width="fill",shrink=0,padding=padding,gap=sp.xs,radius=kit.tokens.radii.medium,fill="surfaceContainer"}
    children[1]=ui.Text{id="title",text=item.label,visible=item.label~="",height=24,font_size=tx.title*4/3,color="onSurface"}
    children[2]=help("detail",item.description or "",inner)
    -- Kit rows use fixed child ids, so each row sits in its own uniquely named wrapper.
    for i,child in ipairs(item.rows or {}) do
        table.insert(children,ui.Column{id="r"..i,width="fill",shrink=0,row(child,true,inner)})
    end
    return ui.Column(children)
end
-- A setting the shell cannot offer: its label and description stay, with the reason as a muted caption (QML SettingsRow).
local function unavailable(item,width)
    return ui.Column{id="unavailable",width="fill",shrink=0,gap=sp.hairline,padding_left=sp.sm,padding_top=sp.sm,padding_bottom=sp.sm,
        ui.Text{id="label",text=item.title,height=20,font_size=tx.body*4/3,color="onSurfaceVariant"},
        help("description",item.description or "",width-sp.sm),help("note",item.note,width-sp.sm)}
end
-- A device or network line (N5, N7): a leading icon or the radio mark of a default device, the title with its
-- state tags, detail and error lines, then a busy ring or the buttons. `more` actions open under the row from
-- its overflow button (`settings.select` holds the open one); a `slider` line spans the card, with a measured
-- `meter` under it. Kit ask: kit.DeviceRow has no tags, mark, overflow or full-width slider.
local function device(item,on,span)
    local id=item.id
    local glyph=kit.tokens.icons.large*4/3
    local function button(n,b,more)
        local armed=on and b.enabled~=false
        local out={id=(more and "more-" or "button-")..n,selected=b.selected,aria_label=item.title..": "..b.label,
            fill=b.selected and "primaryContainer" or "surfaceContainer",color=ui.alpha(b.selected and "onPrimaryContainer" or "onSurface",armed and 1 or .4),
            on_activate=armed and act(b.id) or nil}
        if b.icon then out.text=b.icon return kit.IconButton(out) end
        out.text,out.height,out.padding,out.shrink,out.width=b.label,32,sp.xs,0,sp.xxl+(utf8.len(b.label) or 4)*8
        out.text_align="center"
        return kit.Button(out)
    end
    local head={id="head",width="fill",height=(item.error or "")~="" and 74 or 56,shrink=0,gap=sp.md,align="center",padding_left=sp.sm,padding_right=sp.sm}
    if item.mark then
        local live=on and item.mark.enabled
        head[#head+1]=kit.IconButton{id="mark",text=item.mark.on and "radio_button_checked" or "radio_button_unchecked",fill="transparent",
            color=item.mark.on and "primary" or "onSurfaceVariant",aria_label=item.title..": "..item.mark.label,on_activate=live and act(item.mark.id) or nil}
    elseif item.icon then
        head[#head+1]=ui.Text{id="icon",text=item.icon,width=24,height=24,shrink=0,family="Material Symbols Rounded",font_size=glyph,color="onSurfaceVariant"}
    end
    local size=tx.body*4/3
    local name={id="name",height=20,gap=sp.sm,align="center",
        ui.Text{id="label",text=item.title,width=math.ceil(ui.text_width(item.title,"IBM Plex Sans",size))+sp.hairline,height=20,shrink=1,font_size=size,color=on and "onSurface" or "onSurfaceVariant"}}
    if item.lock then
        name[#name+1]=ui.Text{id="lock",text="lock",width=16,height=16,shrink=0,family="Material Symbols Rounded",font_size=16,color="onSurfaceVariant"}
    end
    for n,tag in ipairs(item.tags or {}) do name[#name+1]=kit.Tag{id="tag-"..n,text=tag} end
    head[#head+1]=ui.Column{id="labels",grow=1,gap=sp.hairline,justify="center",
        ui.Row(name),
        ui.Text{id="description",text=item.detail or "",visible=(item.detail or "")~="",height=16,font_size=tx.caption*4/3,color="onSurfaceVariant"},
        ui.Text{id="error",text=item.error or "",visible=(item.error or "")~="",height=16,font_size=tx.caption*4/3,color="error"}}
    local buttons={id="buttons",gap=sp.xs,align="center",shrink=0}
    if item.busy then
        -- shortcut: the ring does not turn (as kit.DeviceRow's); animate it when the kit's does.
        buttons[1]=ui.Box{id="busy",width=24,height=24,shrink=0,
            ui.Arc{id="track",position="absolute",left=3,top=3,width=18,height=18,start_angle=0,sweep_angle=360,stroke_width=2,color="outlineVariant"},
            ui.Arc{id="ring",position="absolute",left=3,top=3,width=18,height=18,start_angle=-90,sweep_angle=90,stroke_width=2,color="primary"}}
    else
        for n,b in ipairs(item.slider and {} or item.buttons or {}) do buttons[n]=button(n,b) end
        if item.more then
            buttons[#buttons+1]=kit.IconButton{id="overflow",text=opened==id and "expand_less" or "expand_more",fill="transparent",
                aria_label=item.title..": "..ui.tr("bead.settings.more"),on_activate=on and ui.action("settings.dropdown",id) or nil}
        end
    end
    head[#head+1]=ui.Row(buttons)
    local lines={id="device",width="fill",shrink=0,gap=0,wrap(ui.Row(head),span)}
    if item.more and opened==id and not item.busy then
        local more={id="more",width="fill",height=40,shrink=0,gap=sp.xs,align="center",justify="end",padding_right=sp.sm}
        for n,b in ipairs(item.more) do more[n]=button(n,b,true) end
        lines[#lines+1]=ui.Row(more)
    end
    local s=item.slider
    if s then
        -- The card's inner width: the window less the rail, the gutters and the card and row padding.
        local viewport=ui.resolve_for_check(ui.bind("bead.viewport.width")) or ui.resolve_for_check(ui.bind("window.width"))
        local level={id="level",width="fill",height=40,shrink=0,gap=sp.md,align="center",padding_left=sp.sm,padding_right=sp.sm}
        for n,b in ipairs(item.buttons or {}) do level[n]=button(n,b) end
        local width=math.max(120,viewport-2*sp.lg-RAIL-sp.xxl-2*sp.xl-2*sp.sm-#level*(40+sp.md)-48-sp.md-sp.lg)
        level[#level+1]=on and s.enabled and kit.Slider{id="slider",value=s.value,min=s.min,max=s.max,step=s.step,width=width,label=s.label,
                on_change="settings.do",change_arg=function(n) return s.prefix..n end}
            or kit.LevelMeter{id="slider",value=s.value/(s.max-s.min),width=width}
        level[#level+1]=ui.Text{id="percent",text=s.text,width=48,height=24,shrink=0,font_size=tx.caption*4/3,text_align="right",color="onSurface"}
        lines[#lines+1]=ui.Row(level)
        if item.meter then
            lines[#lines+1]=ui.Row{id="meter",width="fill",height=12,shrink=0,padding_left=sp.sm+#(item.buttons or {})*(40+sp.md)+6,
                kit.LevelMeter{id="input-level",value=item.meter,width=width-12,height=4,label=ui.tr("bead.settings.sound-level")}}
        end
    end
    return ui.Column(lines)
end
local control
-- A row whose change failed says why under it (A10); an opened search result is washed until the next action.
function row(item,inside,width)
    width=width or PAGE
    local node=control(item,inside,item.indent and width-sp.xl or width)
    -- A9: a row that depends on another sits indented under it.
    if item.indent then node=ui.Column{id="dependent",width="fill",shrink=0,padding_left=sp.xl,node} end
    if item.error and item.kind~="device" then
        node=ui.Column{id="failed",width="fill",shrink=0,gap=sp.hairline,node,
            ui.Text{id="error",text=item.error,width="fill",height=16,padding_left=sp.sm,font_size=tx.caption*4/3,color="error"}}
    end
    if item.found then
        node=ui.Column{id="found",width="fill",shrink=0,radius=kit.tokens.radii.small,fill=ui.alpha("primaryVivid",.14),node}
    end
    return node
end
function control(item,inside,width)
    local on=item.enabled and (writable or item.own)
    local id=item.id
    local k=item.kind
    local node
    if k=="section" then return section(item)
    elseif k=="help" and item.note then return unavailable(item,width)
    elseif k=="help" then return help("help",item.label or "",width,20)
    elseif k=="link" then
        -- A row that opens a page or a tool (D12): title and description like every row, a chevron at the
        -- right. Inside a section card the row is flat; at the top of a page it is its own card.
        local live=item.enabled~=false
        local glyph=kit.tokens.icons.medium*4/3
        local pad=inside and sp.sm or sp.md
        local detail=help("detail",item.description or "",width-pad-sp.sm-sp.md-glyph)
        return ui.Button{id="link",width="fill",height=math.max(56,20+sp.hairline+detail.props.height+2*sp.sm),shrink=0,radius=kit.tokens.radii.small,padding_left=pad,padding_right=sp.sm,
            fill=inside and "transparent" or "surfaceContainer",hover_fill=live and (inside and ui.alpha("onSurface",.08) or "surfaceContainerHigh") or nil,
            aria_label=item.label,on_activate=live and act(item.action or "page:"..item.page) or nil,
            ui.Row{width="fill",height="fill",align="center",gap=sp.md,
                ui.Column{grow=1,justify="center",gap=sp.hairline,
                    ui.Text{id="label",text=item.label,height=20,font_size=tx.body*4/3,color=live and "onSurface" or "onSurfaceVariant"},
                    detail},
                ui.Text{id="chevron",text=item.chevron or "chevron_right",family="Material Symbols Rounded",width=glyph,height=glyph,shrink=0,font_size=glyph,color="onSurfaceVariant"}}}
    elseif k=="info" then
        return wrap(kit.InfoRow{id="info",label=item.label,description=item.description,value=item.value},width)
    elseif k=="wallpaper-scene" then
        local viewport=ui.resolve_for_check(ui.bind("bead.viewport.width")) or ui.resolve_for_check(ui.bind("window.width"))
        local preview_w=math.max(1,viewport-2*sp.lg-RAIL-sp.xxl-2*sp.md)
        local preview_h=math.min(preview_w*9/16,sp.huge*12)
        local label_w=math.ceil(ui.text_width(item.open_label,"IBM Plex Sans",tx.body*4/3))+sp.hairline
        local icon_w=kit.tokens.icons.medium*4/3
        local picker_w=sp.huge+icon_w+sp.sm+label_w
        local picker_h=math.max(sp.huge+sp.hairline,math.ceil(tx.body*4/3*1.35)+sp.md)
        local preview=item.preview~="" and ui.Image{id="preview",width="fill",height=preview_h,shrink=0,
            icon=item.preview,image_fit="cover",clip_polygon=preview_clip(preview_w,preview_h),aria_label=item.name} or
            ui.Box{id="preview-empty",width="fill",height=preview_h,shrink=0,radius=kit.tokens.radii.medium,
                fill="surfaceContainerHigh",
                ui.Text{id="preview-icon",width="fill",height="fill",text="image",family="Material Symbols Rounded",
                    font_size=kit.tokens.icons.large*2,color="onSurfaceVariant",text_align="center"}}
        return ui.Column{id="wallpaper-scene",width="fill",shrink=0,gap=sp.sm,
            preview,
            ui.Row{id="scene-details",width="fill",height=sp.huge+sp.sm,align="center",gap=sp.md,
                ui.Column{id="scene-text",grow=1,justify="center",gap=sp.hairline,
                    ui.Text{id="scene-name",text=item.name,width="fill",height=20,font_size=tx.body*4/3,color="onSurface"},
                    ui.Text{id="scene-kind",text=item.scene_kind,width="fill",height=16,font_size=tx.caption*4/3,color="onSurfaceVariant"}},
                kit.Button{id="open-picker",width=picker_w,shrink=0,height=picker_h,padding_left=sp.huge/2,padding_right=sp.huge/2,
                    radius=kit.tokens.radii.full,fill="surfaceContainerHigh",hover_fill="surfaceContainerHighest",
                    aria_label=ui.tr("bead.settings.wallpaper-open"),activate_on_release=true,on_activate=on and act("do:open|wallpaper") or nil,
                    ui.Row{width=picker_w-sp.huge,height="fill",align="center",gap=sp.sm,
                        ui.Text{id="picker-icon",text="wallpaper",family="Material Symbols Rounded",
                            width=icon_w,height=icon_w,font_size=icon_w,color="onSurface"},
                        ui.Text{id="picker-label",text=item.open_label,width=label_w,shrink=0,height=22,font_size=tx.body*4/3,color="onSurface"}}}}
        }
    elseif k=="actions" then
        if #item.options>3 or item.chips then
            -- A row that is off offers dim chips (the kit builds every chip's action, so the name stays set).
            -- A `chips` row sizes its chips by label (long labels such as display modes need 10 px a character).
            local chips=item.options
            if item.chips or not on then
                chips={}
                for i,o in ipairs(item.options) do
                    chips[i]={id=o.id,label=o.label,selected=o.selected,enabled=on and o.enabled~=false,
                        width=item.chips and 2*sp.md+8+(utf8.len(o.label) or 4)*10 or nil}
                end
            end
            local row=kit.ChipsRow{id="chips",label=item.label,description=item.description,enabled=on,items=chips,per_row=item.per_row,on_change="settings.do"}
            local text,w=item.description or "",width-2*sp.sm
            if not fits(text,w) then
                -- shortcut: kit.ChipsRow's description is its second child, one 16 px line.
                row.children[2]=help("description",text,w)
                row.props.height+=row.children[2].props.height-16
            end
            return row
        end
        node=wrap(kit.ChoiceRow{id="actions",label=item.label,description=item.description,enabled=on,options=item.options,on_change="settings.do"},width)
    elseif k=="device" then
        return device(item,on,width)
    elseif k=="level" then
        -- What is left of a countdown, as a draining bar.
        return ui.Row{id="level",width="fill",height=12,shrink=0,align="center",padding_left=sp.sm,padding_right=sp.sm,
            kit.LevelMeter{id="left",value=item.value,width="fill",height=4}}
    elseif k=="field" then
        -- A name typed into the page's edit field (a hidden network); Escape leaves the form.
        return kit.FormRow{id="field",label=item.label,description="",enabled=on,
            kit.TextInput{id="input",text=ui.bind("settings.edit.text"),width=240,outlined=true,autofocus=true,aria_label=item.label,on_cancel=act("do:cancel")}}
    elseif k=="picker" then
        local picker=kit.PickerList{id="picker",label=item.label,placeholder=item.placeholder,enabled=on,items=item.items,empty=item.empty,more=item.more,
            field=ui.bind("settings.pick.text"),on_pick="settings.do"}
        if item.description and item.description~="" then
            table.insert(picker.children,2,help("description",item.description,width-2*sp.sm,20))
        end
        return picker
    elseif k=="secret" then
        return kit.SecretRow{id="secret",label=item.label,enabled=on,field=ui.bind("settings.secret"),revealed=ui.bind("settings.reveal"),
            on_toggle=act("do:reveal"),on_join=act(item.join),on_cancel=act(item.cancel),join_label=item.join_label,cancel_label=item.cancel_label,
            show_label=ui.tr("bead.panel.network-password-show"),hide_label=ui.tr("bead.panel.network-password-hide")}
    elseif k=="toggle" then
        -- `action` is a device or app switch (a `do:` op); `tag` says its state beside the switch.
        local form={id="toggle",label=item.label,description=item.description,enabled=on}
        if item.tag then form[1]=kit.Tag{id="tag",text=item.tag} end
        form[#form+1]=kit.Switch{id="switch",checked=item.checked,aria_label=item.label,on_activate=on and act(item.action or "set:"..id) or nil}
        node=wrap(kit.FormRow(form),width)
    elseif k=="choice" then
        node=wrap(segment.Row{id="choice",label=item.label,description=item.description,enabled=on,options=item.options,on_change="settings.do"},width)
    elseif k=="select" then
        -- A drop-down (QML NacreSelect): a field with the current choice; the list opens under it. `filter` rows
        -- (many options) carry the page's shared search field and only the matching options.
        node=kit.SelectRow{id="select",label=item.label,description=item.description,enabled=on,text=item.text,options=item.options,
            width=sp.huge*(item.wide and 10 or 8),open=opened==id,on_toggle=ui.action("settings.dropdown",id),on_change="settings.do",
            scroll=ui.bind("settings.select.scroll"),field=item.filter and ui.bind("settings.pick.text") or nil,
            placeholder=item.filter,empty=item.empty,more=item.more}
        node.children[1]=wrap(node.children[1],width)
    elseif k=="number" then
        local n=item.number
        node=wrap(kit.NumberRow{id="number",label=item.label,description=item.description,enabled=on,text=item.text,unit=item.unit~="" and " "..item.unit or "",
            at_min=item.at_min,at_max=item.at_max,
            on_decrease=act("set:"..id.."|"..(n-item.step)),on_increase=act("set:"..id.."|"..(n+item.step))},width)
    elseif k=="text" then
        node=wrap(kit.TextRow{id="text",label=item.label,description=item.description,enabled=on,text=item.text,swatch=item.swatch,
            editing=item.editing,field=ui.bind("settings.edit.text"),on_edit=act("edit:"..id),on_save=act("set:"..id),on_cancel=act("cancel"),
            save_label=ui.tr("bead.settings.save"),cancel_label=ui.tr("bead.common.cancel")},width)
    elseif k=="switches" then
        -- N3: every choice of a list is a row with its own switch, so the list shows what is on. Rows
        -- that can move carry up and down; "Add" opens the catalogue only when asked for.
        local rows={id="items",width="fill",gap=sp.xs,shrink=0}
        for i,it in ipairs(item.items) do
            local buttons={id="buttons",gap=sp.xs,align="center"}
            if item.reorder then
                -- An arrow with nowhere to go is dim.
                for n,way in ipairs{{"up","arrow_upward",it.up,ui.tr("bead.settings.move-up")},{"down","arrow_downward",it.down,ui.tr("bead.settings.move-down")}} do
                    local can=on and way[3]~=""
                    buttons[n]=kit.IconButton{id=way[1],text=way[2],color=ui.alpha("onSurface",can and 1 or .3),
                        aria_label=it.label.." "..way[4],on_activate=can and act(way[3]) or nil}
                end
            end
            buttons[#buttons+1]=kit.Switch{id="switch",checked=it.on,aria_label=it.label,on_activate=on and it.flip~="" and act(it.flip) or nil}
            rows[i]=kit.FormRow{id="item-"..i,label=it.label,description="",height=40,enabled=on and it.on,ui.Row(buttons)}
        end
        local list={id="switches",width="fill",shrink=0,gap=sp.xs,padding=sp.sm,
            ui.Text{id="label",text=item.label,visible=item.label~="",height=20,font_size=tx.body*4/3,color=on and "onSurface" or "onSurfaceVariant"}}
        if (item.description or "")~="" then list[2]=help("description",item.description,width-2*sp.sm,20) end
        list[#list+1]=ui.Column(rows)
        if item.add and item.editing then
            list[#list+1]=kit.PickerList{id="choices",label=item.add,enabled=on,placeholder=ui.tr("bead.settings.choice-filter"),
                items=item.choices,empty=ui.tr("bead.settings.no-results"),field=ui.bind("settings.pick.text"),on_pick="settings.do"}
            list[#list+1]=kit.Button{id="cancel",text=ui.tr("bead.common.cancel"),width=120,height=32,padding=sp.xs,on_activate=act("cancel")}
        elseif item.add then
            list[#list+1]=kit.PillButton{id="add",label=item.add,glyph="add",label_width=ui.text_width(item.add,"IBM Plex Sans",tx.body*4/3),
                on_activate=on and act("edit:"..id) or nil}
        end
        return ui.Column(list)
    elseif k=="table" then
        -- A4: two lists (symbols, names) as one table; a clicked cell is edited in place.
        return ui.Column{id="table",width="fill",shrink=0,gap=sp.xs,padding=sp.sm,
            ui.Text{id="label",text=item.label,height=20,font_size=tx.body*4/3,color=on and "onSurface" or "onSurfaceVariant"},
            help("description",item.description or "",width-2*sp.sm,20),
            -- shortcut: the kit's name cell is as wide as the whole row, so the row runs past the card by its other
            -- cells (22+10+64+10); the padding takes that back. Drop it when kit.TableEditor fits its row.
            ui.Column{id="fit",width="fill",shrink=0,padding_right=106,
                kit.TableEditor{id="rows",label=item.label,enabled=on,rows=item.rows,editing=item.cell,field=ui.bind("settings.edit.text"),
                    short_family="Material Symbols Rounded",long_placeholder=ui.tr("bead.settings.table-name"),
                    on_edit="settings.do",on_save=act("set:"..id),on_cancel=act("cancel")}}}
    elseif k=="list" then
        node=kit.ListEditor{id="list",label=item.label,enabled=on,items=item.items,editing=item.editing,field=ui.bind("settings.edit.text"),
            on_edit=act("edit:"..id),on_save=act("set:"..id.."|add"),on_cancel=act("cancel"),on_remove="settings.do",remove_prefix="set:",reorder=item.reorder,up_label=ui.tr("bead.settings.move-up"),down_label=ui.tr("bead.settings.move-down"),
            add_label=ui.tr("bead.settings.add"),remove_label=ui.tr("bead.settings.remove"),
            save_label=ui.tr("bead.settings.save"),cancel_label=ui.tr("bead.common.cancel")}
        -- kit.ListEditor has no description; it goes under the label, as a picker's does.
        if (item.description or "")~="" then table.insert(node.children,2,help("description",item.description,width-2*sp.sm,20)) end
    else
        return help("help",item.label or "",width,20)
    end
    if item.staged then
        return ui.Column{id="staged",width="fill",shrink=0,gap=sp.xs,node,
            kit.ApplyBar{id="apply-bar",text=ui.tr("bead.settings.requires-apply"),apply_label=ui.tr("bead.settings.apply"),
                discard_label=ui.tr("bead.settings.discard"),on_apply=act("apply:"..id),on_discard=act("discard")}}
    end
    return node
end
-- B0067: the QML window: a 64 px header (logo, window title, current page at the right) over a rule, then a raised
-- rail and the page with section cards, inset by lg.
local function header()
    return ui.Column{id="header-box",width="fill",height=65,shrink=0,
        ui.Row{id="header",width="fill",height=64,shrink=0,align="center",gap=sp.lg,padding_left=sp.xl,padding_right=sp.xl,
            ui.Image{id="logo",path="settings/assets/nacre-logo.themed.svg",width=kit.tokens.icons.hero,height=kit.tokens.icons.hero,shrink=0,aria_label=ui.tr("bead.settings.title")},
            ui.Text{id="window-title",text=ui.tr("bead.settings.title"),height=28,grow=1,shrink=1,font_size=tx.title*4/3,color="onSurface"},
            ui.Text{id="current",text=ui.bind("settings.title"),width="content",height=20,font_size=tx.caption*4/3,color="onSurfaceVariant"},
            -- NCV2: Dock goes back to the control centre, on this page's section, and closes the window.
            kit.IconButton{id="dock",text="dock_to_right",font_size=17*4/3,width=sp.huge,height=sp.huge,padding=0,radius=kit.tokens.radii.full,shrink=0,
                fill="transparent",hover_fill="surfaceContainerHighest",color="onSurface",aria_label=ui.tr("bead.panel.window-dock"),on_activate=act("dock")}},
        ui.Box{id="rule",width="fill",height=1,fill="outlineVariant"}}
end
local description=help("description",ui.resolve_for_check(ui.bind("settings.description")) or "",PAGE,20,tx.body*4/3)
description.props.visible=not searching
return ui.Column{id="settings",width="100%",height="100%",fill="surface",
    header(),
    ui.Row{id="body",width="fill",grow=1,padding=sp.lg,gap=sp.xxl,
    ui.Column{id="sidebar",width=RAIL,height="100%",shrink=0,padding=sp.md,gap=sp.sm,radius=kit.tokens.radii.medium,fill="surfaceContainer",
        kit.TextInput{id="search",text=ui.bind("settings.search"),placeholder=ui.tr("bead.settings.search-placeholder"),
            height=sp.huge+sp.md,fill="surface",border_width=1,border_color="outlineVariant",
            width="fill",aria_label=ui.tr("bead.settings.search-placeholder")},
        require("bead.widgets.kit.virtual-list"){id="nav-scroll",scroll=ui.bind("settings.nav.scroll"),width="fill",grow=1,
            window_height=WINDOW_HEIGHT,model=ui.bind("settings.nav"),key="id",gap=sp.xs,repeat_id="nav",
            row_height=function(item) return item.kind=="group" and sp.huge+sp.hairline or sp.huge+sp.compact end,render=nav},
        },
    ui.Column{id="content",grow=1,height="100%",gap=sp.sm,
        crumb(),
        ui.Text{id="title",text=ui.bind("settings.title"),height=32,font_size=tx.headline*4/3,color="onSurface"},
        description,
        ui.Text{id="readonly",text=ui.tr("bead.settings.read-only"),visible=ui.bind("settings.readonly"),height=20,font_size=tx.caption*4/3,color="onSurfaceVariant"},
        ui.Text{id="message",text=ui.bind("settings.message"),height=20,font_size=tx.caption*4/3,color="error"},
        ui.Text{id="notice",text=ui.bind("settings.notice"),visible=ui.bind("settings.noticed"),height=20,font_size=tx.caption*4/3,color="primary"},
        ui.Text{id="empty",text=ui.tr("bead.settings.no-results"),visible=ui.bind("settings.empty"),height=20,font_size=tx.body*4/3,color="onSurfaceVariant"},
        ui.Scroll{id="items-scroll",scroll=ui.bind("settings.scroll"),grow=1,
            ui.Column{id="items",width="fill",gap=searching and sp.xs or sp.xl,
                ui.Repeat{id="rows",model=ui.bind("settings.items"),key="id",render=function(item) return row(item) end}}}}}}
