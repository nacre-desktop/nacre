-- SPDX-License-Identifier: GPL-3.0-only
-- Control center (B0049): the QML right-hand sidebar as Luau over kit components. Tiles come from
-- `tiles.luau`; the host projects only data. Sizes are multiples of the shared scale.
local ui=require("bead.ui")
local kit=require("bead.kit")
local reg=require("./tiles")
local T=kit.tokens
local function get(name) return ui.resolve_for_check(ui.bind(name)) end
local popup=get("view.edge")=="top"
-- The design's control centre: the host gives its width (`Frame::side_width`, 380..520 px) and, without a frame, `cc.sheet` for the floating card's chrome.
local sheet=not popup and get("cc.sheet") and get("view.form")~="window" -- a window has no card chrome (D1 section 5)
local width=get("view.width")
local wide=not popup and type(width)=="number" and width>0 and width
local W,PAD,GAP=popup and 410 or (wide or reg.layout.width),popup and 15 or T.spacing.xl,popup and 12 or T.spacing.sm
local INNER=W-2*PAD
local BODY,CAPTION=T.text.body*4/3,T.text.caption*4/3
local HEAD=T.spacing.huge
-- QML NacreControlSurface: content starts 14 px down, the status row is 32 tall with 3 px between its parts, a
-- page header 36 tall, and the page 18 px under the status row (14 under a header). Tool buttons are 32 px circles.
local TOP,HEADER,STATUS_GAP,HEADER_GAP=popup and 15 or T.spacing.lg,T.spacing.huge+T.spacing.xs,3,5
local ROW=T.spacing.huge+T.spacing.md
local page=get("cc.page")
-- `cc.detail` outlives a page change, so it only counts on the detail page.
local detail_id=page=="detail" and get("cc.detail") or ""
local window=get("view.form")=="window"
-- A window's header (title and Dock button) is the status row on the overview and its own row over every other page;
-- it sits over the page, never inside it.
local Header=require("../ui/components/window-header")
local HEAD_ROW=window and not popup and HEAD+GAP or 0
-- The dock is as tall as the frame's room (`cc.max_height`, the host's `Frame::side_height`); a window takes the tile's height.
local max=get("cc.max_height")
local view_height=get("view.height")
local DOCK_H=window and type(view_height)=="number" and view_height>0 and view_height or max
local src,views={},{}
for _,s in ipairs(get("cc.src")) do src[s.id]=s end
for _,v in ipairs(get("cc.views")) do views[v.id]=true end
local function usable(t)
    if t.source then
        local s=src[t.source]
        return s~=nil and s.available==true and (not t.need or s[t.need]==true)
    end
    if t.view then return views[t.view]==true end
    return t.page~=nil or t.open~=nil
end
local function supported(t)
    local s=t.source and src[t.source]
    return not t.hide_unsupported or (s~=nil and s.available==true)
end
local defaults={}
for _,t in ipairs(reg.tiles) do if t.default then table.insert(defaults,t.id) end end
local order
local function ids(list) local out={} for i,item in ipairs(list) do out[i]=item.id end return out end
if get("cc.edited") then order=ids(get("cc.order")) elseif get("cc.saved_known") then order=ids(get("cc.saved")) else order=defaults end
local function present(list)
    local out={}
    for _,id in ipairs(list) do out[id]=true end
    return out
end
local function glyph(id,name,color,size)
    local px=size or T.icons.large*4/3
    return ui.Text{id=id,text=name,family="Material Symbols Rounded",font_size=px,width=px+2,height=24,shrink=0,color=color or "onSurface"}
end
local function stack(id,items,spacing)
    spacing=spacing or GAP
    local kids={id=id,width=INNER,gap=spacing,shrink=0}
    local total=0
    for i,item in ipairs(items) do kids[#kids+1]=item[1] total=total+item[2]+(i>1 and spacing or 0) end
    kids.height=total
    return ui.Column(kids),total
end
-- Width of `text` at `size` px in whole pixels, one spare: a box cut to the exact advance can wrap its last glyph.
local function textw(text,size)
    return math.ceil(ui.text_width(text,ui.default_font_family,size,500))+1
end
-- A QML `NacreControlButton`: a 32 px circle, glyph at 17 pt, no fill until hovered; `selected` fills it. It takes no
-- focus ring (QML shows none for a page opened without the keyboard).
local function tool(id,icon,label,action,selected)
    return kit.IconButton{id=id,text=icon,aria_label=label,width=HEAD,height=HEAD,padding=0,radius=T.radii.full,font_size=17*4/3,
        fill=selected and "primaryContainer" or "transparent",color=selected and "onPrimaryContainer" or "onSurface",
        hover_fill="surfaceContainerHighest",focus_ring=false,on_activate=action}
end
-- NCV2: a section's page in the Settings window; the header's Detach tool hands over to it (and the panel closes).
local SETTINGS_PAGE={network="network",vpn="network",bluetooth="bluetooth",battery="power",audio="sound",calendar="date-time-language",
    notifications="notifications",dnd="notifications",updates="system",session="power"}
local function header(title,back,tools,arrow)
    local row={id="header",width=INNER,height=HEADER,gap=HEADER_GAP,align="center"}
    local to=not popup and not window and SETTINGS_PAGE[detail_id]
    if to then
        tools=table.clone(tools or {})
        table.insert(tools,tool("detach","open_in_new",ui.tr("bead.panel.control-open-settings"),ui.action("cc.do","open:settings:"..to)))
    end
    if back and (arrow or not wide) then row[#row+1]=tool("back","arrow_back",ui.tr("bead.panel.control-back"),back)
    elseif back then
        -- The "‹ Control centre" pill: returns to the overview (or, on the catalog, to the editor). It is as tall as the
        -- title line, so both centre on the row; the chevron's own side bearing is most of its left inset, and the
        -- right inset matches the two together.
        local label=ui.tr("bead.panel.control-overview")
        local icon=T.icons.medium*4/3
        local text_w=textw(label,CAPTION)
        local chip_w=T.spacing.xs+icon+2+text_w+T.spacing.md
        row.gap=T.spacing.md
        row[#row+1]=kit.Button{id="back",width=chip_w,height=HEAD,padding=0,radius=T.radii.full,shrink=0,fill=ui.alpha("onSurface",.07),hover_fill=ui.alpha("onSurface",.12),
            focus_ring=false,aria_label=ui.tr("bead.panel.control-back"),on_activate=back,
            ui.Row{id="back-row",width=chip_w,height=HEAD,padding_left=T.spacing.xs,align="center",
                glyph("back-icon","chevron_left","onSurfaceVariant",icon),
                ui.Text{id="back-label",text=label,width=text_w,height=18,shrink=0,font_size=CAPTION,font_weight=500,color="onSurfaceVariant"}}}
    end
    row[#row+1]=ui.Text{id="title",text=title,height=HEAD,grow=1,shrink=1,font_size=T.text.headline*4/3,font_weight=500,color="onSurface"}
    for _,item in ipairs(tools or {}) do row[#row+1]=item end
    return {ui.Row(row),HEADER}
end
local function message()
    local text=get("cc.message")
    if text=="" and get("cc.writable") then return nil end
    return {ui.Text{id="message",text=text~="" and text or ui.tr("bead.panel.control-readonly"),width=INNER,height=CAPTION*3,font_size=CAPTION,
        color=text~="" and "error" or "onSurfaceVariant"},CAPTION*3}
end
-- Design review D4 (N0238) geometry: 56 px slider rows with a 28 px end button, 64 px tiles two per row,
-- 36 px chips that wrap, and 72 px notification rows. Sections carry stable ids (sliders, tiles, chips,
-- notices) so a later unit (D5) can scroll the grown peek to them.
local TILE_GAP,END,CHIP_H=T.spacing.compact,28,36
local function act(t,verb) return ui.action("cc.do",verb..":"..t.source) end
-- A 28 px circle at the end of a slider row (the output device on volume, mic mute on brightness).
local function end_button(id,icon,label,action,ink)
    return kit.IconButton{id=id,text=icon,aria_label=label,width=END,height=END,padding=0,radius=T.radii.full,shrink=0,
        font_size=T.icons.medium*4/3,fill="surface",hover_fill="surfaceContainerHighest",color=ink or "onSurfaceVariant",on_activate=action}
end
-- Level row: icon button (mute) at the left, the stepped slider, the value 38 px wide, then `tail` (an end button).
local function slider_row(t,w,h,tail)
    local s=t.source and src[t.source] or {}
    local label=ui.tr(t.label)
    local armed=s.set==true
    local tail_w=tail and END+T.spacing.sm or 0
    local slider_w=w-4-HEAD-T.spacing.sm*2-48-tail_w
    local slider_props={id="level",width=slider_w,value=s.value or 0,min=0,max=100,step=5,label=label,enabled=armed,
        on_change=armed and "cc.do" or nil,change_arg=function(n) return "set:"..t.source..":"..n end,
        echo_value=type(s.value_steps)=="number" and s.value_steps>0 and function(n) return math.floor(n/100*s.value_steps+.5)/s.value_steps*100 end or nil,
        pointer_format={prefix="set:"..t.source..":",precision=3},
        local_label=s.status and s.status~="" and {id="../value",format={prefix="",suffix="%",precision=0}} or nil}
    return ui.Row{id="tile-"..t.id,width=w,height=h,padding_left=2,padding_right=2,gap=T.spacing.sm,align="center",
        kit.IconButton{id="toggle",text=s.icon or t.icon,aria_label=label,width=HEAD,height=HEAD,padding=0,radius=T.radii.full,shrink=0,font_size=17*4/3,
            fill="transparent",hover_fill=ui.alpha("onSurface",.08),color="primary",on_activate=s.toggle and act(t,"toggle") or nil},
        kit.Slider(slider_props),
        ui.Text{id="value",text=kit.SliderValue(slider_props,s.status or ""),width=48,height=20,shrink=0,text_align="right",font_size=CAPTION,color="onSurfaceVariant"},
        tail}
end
-- The appearance segment: Light | Dark | Auto in one pill (QML NacreControlAppearance), 4 px inside, 2 px between.
local function segment(t,h)
    local s=src[t.source] or {}
    local modes={{"light","light_mode","bead.panel.control-mode-light"},{"dark","dark_mode","bead.panel.control-mode-dark"},
        {"auto","brightness_auto","bead.panel.control-mode-auto"}}
    local inset,between,icon=T.spacing.xs,T.spacing.hairline,T.icons.medium*4/3
    local row={id="tile-"..t.id,height=h,padding=inset,gap=between,radius=T.radii.full,fill=ui.alpha("onSurface",.045),align="center",shrink=0}
    local w=2*inset+(#modes-1)*between
    for i,m in ipairs(modes) do
        local picked=s.mode==m[1]
        local name=ui.tr(m[3])
        local text_w=textw(name,CAPTION)
        local seg=T.spacing.compact*2+icon+T.spacing.xs+text_w
        w=w+seg
        row[i]=kit.Button{id="mode-"..m[1],width=seg,height=h-2*inset,padding=0,radius=T.radii.full,selected=picked,
            fill=picked and ui.alpha("onSurface",.12) or "transparent",hover_fill=picked and ui.alpha("onSurface",.12) or ui.alpha("onSurface",.06),aria_label=name,
            on_activate=s.toggle and ui.action("cc.do","choose:"..t.source..":"..m[1]) or nil,
            ui.Row{id="mode-row-"..m[1],width=seg,height=h-2*inset,gap=T.spacing.xs,align="center",justify="center",
                glyph("mode-icon-"..m[1],m[2],picked and "onSurface" or "onSurfaceVariant",icon),
                ui.Text{id="mode-label-"..m[1],text=name,width=text_w,height=18,shrink=0,font_size=CAPTION,font_weight=500,
                    color=picked and "onSurface" or "onSurfaceVariant"}}}
    end
    row.width=w
    return ui.Row(row),w
end
-- A chip: icon, label and an optional count badge in a pill; `on` fills it with the primary container.
local function chip(id,label,icon,action,on,count,h)
    h=h or CHIP_H
    local armed=action~=nil
    local ink,icon_ink=on and "onPrimaryVivid" or "onSurface",on and "onPrimaryVivid" or "onSurfaceVariant"
    local icon_px=T.icons.medium*4/3
    local text_w=textw(label,CAPTION)
    local w=T.spacing.compact+icon_px+T.spacing.xs+text_w+T.spacing.lg
    local badge
    if count and count>0 then
        local text=tostring(count)
        local bw=math.max(15,textw(text,T.text.caption)+4)
        badge=ui.Box{id="badge",position="absolute",left=T.spacing.compact+icon_px-bw+6,top=(h-icon_px)/2-5,width=bw,height=15,radius=T.radii.full,fill="primaryVivid",
            ui.Text{id="count",text=text,width=bw,height=15,text_align="center",font_size=T.text.caption,font_weight=600,color="onPrimaryVivid"}}
    end
    return kit.Button{id=id,width=w,height=h,padding=0,shrink=0,radius=T.radii.full,selected=on,
        fill=ui.alpha(on and "primaryVivid" or "surfaceContainer",armed and 1 or .4),hover_fill=on and "primaryVivid" or "surfaceContainerHigh",
        aria_label=label,on_activate=action,
        ui.Row{id=id.."-row",width=w,height=h,padding_left=T.spacing.compact,gap=T.spacing.xs,align="center",
            glyph(id.."-icon",icon,icon_ink,icon_px),
            ui.Text{id=id.."-label",text=label,width=text_w,height=18,shrink=0,font_size=CAPTION,font_weight=500,color=ink}},
        badge},w
end
-- A section row on a hairline: icon, name over detail, then one right-hand column as wide as the switch for the switch
-- or a count badge. The main button is the whole row but the switch, so a click anywhere on it acts, and the switch
-- keeps its own focus target. Nothing is boxed; the hairline is part of the row's height (h + 1).
local RULE=ui.alpha("onSurface",.07)
local SWITCH=T.spacing.huge+T.spacing.lg -- kit.Switch's width
local function sect_row(p,w,h)
    local main_w=p.switch and w-SWITCH or w
    local icon_px=T.icons.large*4/3
    local text_w=w-SWITCH-T.spacing.xs-(icon_px+2)-2*T.spacing.md
    local lines={ui.Text{id="label",text=p.label,width=text_w,height=22,font_size=BODY,font_weight=500,color="onSurface"}}
    if p.detail and p.detail~="" then lines[2]=ui.Text{id="detail",text=p.detail,width=text_w,height=18,font_size=CAPTION,color="onSurfaceVariant"} end
    local inner={id="main-row",width=main_w,height=h,padding_left=T.spacing.xs,gap=T.spacing.md,align="center",
        glyph("icon",p.icon,p.on and "primaryVivid" or "onSurfaceVariant"),
        ui.Column(table.move(lines,1,#lines,1,{id="text",width=text_w,height=lines[2] and 40 or 22,shrink=0}))}
    if p.badge then
        inner[#inner+1]=ui.Box{id="badge-column",width=SWITCH,height=h,align="center",justify="center",shrink=0,
            ui.Box{id="badge",width=22,height=18,radius=T.radii.full,fill="error",align="center",justify="center",shrink=0,
                ui.Text{id="count",text=tostring(p.badge),width=22,height=18,text_align="center",font_size=T.text.caption,font_weight=600,color="onError"}}}
    end
    local row={id="row",width=w,height=h,align="center",
        kit.Button{id="main",width=main_w,height=h,padding=0,radius=T.radii.small,fill="transparent",hover_fill=ui.alpha("onSurface",.05),
            aria_label=p.aria or p.label,on_activate=p.main,ui.Row(inner)}}
    if p.switch then row[#row+1]=kit.Switch{id="switch",checked=p.on==true,aria_label=p.label,on_activate=p.toggle} end
    return ui.Column{id=p.id,width=w,height=h+1,gap=0,shrink=0,ui.Row(row),ui.Box{id="rule",width=w,height=1,shrink=0,fill=RULE}}
end
local function build_tile(t,w,h,embedded)
    local s=t.source and src[t.source] or {}
    local label=ui.tr(t.label)
    local opener
    if t.dock and not embedded then opener=ui.action("detail",t.dock)
    elseif t.view and views[t.view] then opener=ui.action("view.open",t.view)
    elseif t.page then opener=ui.action("detail",t.id) end
    if t.kind=="slider" then
        local tail
        if t.id=="volume" and not embedded then
            -- the way to the Sound page: outputs, inputs and each app's volume
            tail=end_button("device","tune",ui.tr("bead.panel.control-sound-settings"),opener)
        elseif t.id=="brightness" and not embedded then
            local mic=src["audio.input"]
            if mic and mic.available then
                -- the mic is an input: its mute lives at the end of the brightness row, red while muted
                tail=end_button("mic",mic.on and "mic_off" or "mic",mic.on and ui.tr("bead.panel.control-mic-unmute") or ui.tr("bead.panel.control-mic"),
                    mic.toggle and ui.action("cc.do","toggle:audio.input") or nil,mic.on and "error" or nil)
            end
        end
        return slider_row(t,w,h,tail)
    elseif t.kind=="segmented" then
        local seg=segment(t,h-T.spacing.md)
        return ui.Column{id="row-"..t.id,width=w,height=h+1,gap=0,shrink=0,
            ui.Row{id="row",width=w,height=h,padding_left=2,gap=T.spacing.md,align="center",
                glyph("icon",t.icon,"onSurfaceVariant"),
                ui.Text{id="label",text=label,width=0,grow=1,height=22,font_size=BODY,font_weight=500,color="onSurface"},seg},
            ui.Box{id="rule",width=w,height=1,shrink=0,fill=RULE}}
    elseif t.kind=="button" then
        local action=t.open and ui.action("cc.do","open:"..t.open) or s.press and act(t,"press") or opener
        return sect_row({id="tile-"..t.id,icon=t.icon,label=label,main=action,
            badge=t.id=="updates" and get("cc.updates")>0 and get("cc.updates") or nil},w,h)
    end
    -- A toggle: the switch shows and flips the state. Rows with a detail page too (Wi-Fi, Bluetooth, VPN, Power mode)
    -- open it from the rest of the row; the others toggle from anywhere on it (or open the page when they cannot).
    local split=(t.dock or t.navigate) and opener or nil
    local toggles=s.toggle and not t.navigate
    return sect_row({id="tile-"..t.id,icon=s.icon or t.icon,label=label,detail=s.status,on=s.on==true,
        main=split or toggles and act(t,"toggle") or opener,switch=toggles or nil,toggle=toggles and act(t,"toggle") or nil,
        aria=split and ui.tr("bead.panel.control-details",{name=label})},w,h)
end
local notice=require("../ui/components/notice-row")
local NOTICE_H=notice.height
-- A notification row (shared with the dashboard's Notifications page); × dismisses (history rows are forgotten).
local function notice_row(n)
    return notice.Row(n,{width=INNER,on_dismiss=n.rev~=nil and ui.action("cc.do","dismiss:notifications:"..n.id.."|"..n.rev) or nil})
end
local function notices_empty()
    local text=get("cc.notice_ready") and ui.tr("bead.panel.control-notices-empty") or ui.tr("bead.panel.control-notices-loading")
    local height=popup and 22 or CAPTION*2
    return {ui.Text{id="notices-empty",text=text,width=INNER,height=height,font_size=popup and BODY or CAPTION,color="onSurfaceVariant"},height}
end
-- The notification section under the chips: the title with the DND and Clear chips, then the newest entries;
-- limit 0 supplies only the heading and status text for the windowed popup list.
local function notices(limit,page)
    local list=get("cc.notices")
    local clear=get("cc.notice_clear")
    local dnd=src["notifications.dnd"]
    local head_h=CHIP_H-6
    local row={id="notices-head",width=INNER,height=head_h,gap=T.spacing.sm,align="center"}
    local title=ui.tr("bead.panel.control-notifications")
    -- the heading opens the full in-panel list (DND lost its chevron: it is a plain toggle)
    row[#row+1]=page and ui.Text{id="notices-title",text="",height=head_h,grow=1,shrink=1,font_size=BODY,color="onSurface"}
        or kit.Button{id="notices-title",height=head_h,grow=1,shrink=1,padding=0,radius=T.radii.small,fill="transparent",hover_fill=ui.alpha("onSurface",.06),
            aria_label=title,on_activate=ui.action("detail","notifications"),
            ui.Text{id="label",text=title,width="fill",height=head_h,font_size=BODY,font_weight=600,color="onSurface"}}
    local on=dnd~=nil and dnd.on==true
    row[#row+1]=chip("notices-dnd",ui.tr("bead.panel.control-pill-dnd"),on and "do_not_disturb_on" or "notifications_active",
        dnd and dnd.toggle and ui.action("cc.do","toggle:notifications.dnd") or nil,on,nil,head_h)
    row[#row+1]=chip("notices-clear",ui.tr("bead.panel.control-pill-clear"),"clear_all",clear and ui.action("cc.do","clear:notifications") or nil,false,nil,head_h)
    local items={{ui.Row(row),head_h}}
    local note=get("cc.notice_note")
    if note and note~="" then
        table.insert(items,{kit.Paragraph{id="notices-window",text=note,width=INNER,font_size=CAPTION,color="onSurfaceVariant"},CAPTION*2})
    end
    if #list==0 then table.insert(items,notices_empty()) end
    for i,n in ipairs(list) do
        if not limit or i<=limit then table.insert(items,{notice_row(n),NOTICE_H}) end
    end
    return items
end
-- Chips wrap into lines by their measured widths.
local function chip_lines(nodes)
    local lines,line,used={},nil,0
    for _,c in ipairs(nodes) do
        if not line or used+TILE_GAP+c[2]>INNER then line={} table.insert(lines,line) used=c[2] else used=used+TILE_GAP+c[2] end
        table.insert(line,c[1])
    end
    local rows={}
    for i,l in ipairs(lines) do rows[i]={ui.Row(table.move(l,1,#l,1,{id="line-"..i,width=INNER,height=CHIP_H,gap=TILE_GAP})),CHIP_H} end
    return rows
end
-- The bell: how many notifications wait, and the way to their list.
local function bell()
    local count=#get("cc.notices")
    local label=ui.tr("bead.panel.control-notifications")
    local badge
    if count>0 then
        local text=count>99 and "99+" or tostring(count)
        local bw=math.max(15,textw(text,T.text.caption)+4)
        badge=ui.Box{id="badge",position="absolute",left=HEAD-bw,top=0,width=bw,height=15,radius=T.radii.full,fill="primaryVivid",
            ui.Text{id="count",text=text,width=bw,height=15,text_align="center",font_size=T.text.caption,font_weight=600,color="onPrimaryVivid"}}
    end
    return ui.Box{id="bell",width=HEAD,height=HEAD,shrink=0,
        tool("notifications","notifications",count>0 and ui.tr("bead.notifications.count",{count=count}) or label,ui.action("detail","notifications")),badge}
end
local function status_row()
    local title=window and ui.tr("bead.panel.control-window-title")
    -- In a window: the title, a gap, the battery, the three tools and the Dock button. Docked: the Detach button ends it.
    local detach=Header.Detach()
    local status_w=window and INNER-5*HEAD-7*STATUS_GAP-T.spacing.sm-Header.title_width(title) or INNER-4*HEAD-4*STATUS_GAP-(detach and HEAD+STATUS_GAP or 0)
    local estimate=get("cc.battery_estimate")
    -- QML: glyph 15 pt, percentage 10 pt medium, estimate 9 pt muted, 5 px apart
    local percent=get("cc.battery")
    local pct,note=T.text.caption*4/3,(T.text.caption-1)*4/3
    local pct_w=textw(percent,pct)
    if window and textw(estimate,note)>status_w-27-pct_w-5 then estimate="" end
    local parts={
        kit.Button{id="battery-status",width=status_w,height=HEAD,padding=0,fill="transparent",hover_fill="transparent",
            aria_label=ui.tr("bead.panel.control-battery-details"),on_activate=ui.action("detail","battery"),
            ui.Row{id="battery-row",width=status_w,height=HEAD,gap=5,align="center",
                glyph("battery-glyph",get("cc.battery_icon"),"primaryVivid",T.icons.medium*4/3),
                ui.Text{id="battery-text",text=percent,width=estimate=="" and status_w-27 or pct_w,height=24,font_size=pct,font_weight=500,color="onSurface"},
                estimate~="" and ui.Text{id="battery-estimate",text=estimate,width=status_w-27-pct_w-5,height=24,font_size=note,color="onSurfaceVariant"} or nil}},
        bell(),
        tool("edit","edit",ui.tr("bead.panel.control-edit"),ui.action("begin",table.concat(order,",")),page=="edit"),
        tool("settings","settings",ui.tr("bead.panel.control-settings"),ui.action("cc.do","open:settings")),
        tool("power","power_settings_new",ui.tr("bead.panel.control-power"),views.session and ui.action("view.open","session") or nil,false),
        detach}
    if window then
        return Header.Header{width=INNER,gap=STATUS_GAP,title=title,edge="right",ui.Box{width=T.spacing.sm,height=1,shrink=0},table.unpack(parts)}
    end
    return ui.Row{id="status",width=INNER,height=HEAD,gap=STATUS_GAP,align="center",table.unpack(parts)}
end
-- NCV2: the docked panel's two tabs under the status row, one pill as the appearance segment: Controls | Settings.
local TABS=not popup and not window
local TAB_H=HEAD+T.spacing.sm
local function tabs()
    local inset,between=T.spacing.xs,T.spacing.hairline
    local seg=(INNER-2*inset-between)/2
    local row={id="tabs",width=INNER,height=HEAD,padding=inset,gap=between,radius=T.radii.full,fill=ui.alpha("onSurface",.045),align="center",shrink=0}
    for i,tab in ipairs({{"home","bead.panel.control-tab-controls"},{"settings","bead.panel.control-settings"}}) do
        local picked=(page=="settings")==(tab[1]=="settings")
        local name=ui.tr(tab[2])
        row[i]=kit.Button{id="tab-"..tab[1],width=seg,height=HEAD-2*inset,padding=0,radius=T.radii.full,selected=picked,
            fill=picked and ui.alpha("onSurface",.12) or "transparent",hover_fill=picked and ui.alpha("onSurface",.12) or ui.alpha("onSurface",.06),aria_label=name,
            on_activate=not picked and ui.action("page",tab[1]) or nil,
            ui.Row{id="tab-row-"..tab[1],width=seg,height=HEAD-2*inset,align="center",justify="center",
                ui.Text{id="label",text=name,width=seg,height=18,shrink=0,text_align="center",font_size=CAPTION,font_weight=500,color=picked and "onSurface" or "onSurfaceVariant"}}}
    end
    return {ui.Box{id="tabs-box",width=INNER,height=TAB_H,padding_top=T.spacing.sm,shrink=0,ui.Row(row)},TAB_H}
end
-- The Settings tab: the search field over the host's rows (`cc.settings_rows`): the index of pages by group, or what
-- the query finds. A row opens the Settings window on its page (`page#row` highlights the setting there); the status
-- row, the tabs and the field stay put and the list scrolls on its own.
local function settings_page()
    local rows=get("cc.settings_rows")
    local first
    for _,item in ipairs(rows) do if item.target then first=item.target break end end
    local FIELD=HEAD+T.spacing.sm
    local items={{status_row(),HEAD},tabs(),
        {ui.Box{id="search-box",width=INNER,height=FIELD+T.spacing.md,padding_top=T.spacing.md,shrink=0,
            kit.TextInput{id="search",text=ui.bind("cc.settings_query"),placeholder=ui.tr("bead.settings.search-placeholder"),width=INNER,height=FIELD,
                fill="surfaceContainer",radius=T.radii.full,padding_left=T.spacing.lg,autofocus=true,aria_label=ui.tr("bead.settings.search-placeholder"),
                on_activate=first and ui.action("cc.do","open:settings:"..first) or nil}},FIELD+T.spacing.md},
        {ui.Box{id="search-gap",width=INNER,height=T.spacing.sm,shrink=0},T.spacing.sm}}
    local used=TOP+PAD+HEAD_ROW
    for _,item in ipairs(items) do used=used+item[2] end
    local room=math.max(ROW,DOCK_H-used)
    if #rows==0 then
        local text=get("cc.settings_ready") and ui.tr("bead.settings.no-results") or ui.tr("bead.panel.control-settings-unavailable")
        table.insert(items,{ui.Text{id="settings-empty",text=text,width=INNER,height=CAPTION*3,padding_top=T.spacing.sm,font_size=CAPTION,color="onSurfaceVariant"},CAPTION*3})
        return stack("settings",items,0)
    end
    local list={id="settings-rows",width=INNER,gap=0,shrink=0}
    local total=0
    local icon_px=T.icons.large*4/3
    local text_w=INNER-T.spacing.xs-(icon_px+2)-2*T.spacing.md
    for i,item in ipairs(rows) do
        if item.kind=="group" then
            local pad=i==1 and T.spacing.xs or T.spacing.lg
            list[#list+1]=ui.Box{id="g"..i,width=INNER,height=pad+22,padding_top=pad,shrink=0,
                ui.Text{id="title",text=item.label,width=INNER,height=22,font_size=CAPTION,font_weight=600,color="onSurfaceVariant"}}
            total=total+pad+22
        else
            -- a found setting says its page under its name
            local sub=item.action and item.description~="" and item.description or nil
            local h=sub and ROW or CHIP_H
            local lines={ui.Text{id="label",text=item.label,width=text_w,height=22,font_size=BODY,color="onSurface"}}
            if sub then lines[2]=ui.Text{id="detail",text=sub,width=text_w,height=18,font_size=CAPTION,color="onSurfaceVariant"} end
            list[#list+1]=kit.Button{id="r"..i,width=INNER,height=h,padding=0,radius=T.radii.small,fill="transparent",hover_fill=ui.alpha("onSurface",.05),shrink=0,
                aria_label=item.label,on_activate=ui.action("cc.do","open:settings:"..item.target),
                ui.Row{id="row",width=INNER,height=h,padding_left=T.spacing.xs,gap=T.spacing.md,align="center",
                    glyph("icon",item.icon or "settings","onSurfaceVariant"),
                    ui.Column(table.move(lines,1,#lines,1,{id="text",width=text_w,height=sub and 40 or 22,shrink=0}))}}
            total=total+h
        end
    end
    list.height=total
    local shown=math.min(total,room)
    table.insert(items,{ui.Scroll{id="settings-scroll",scrollbar=false,scroll=ui.bind("cc.settings_scroll"),width=INNER,height=shown,ui.Column(list)},shown})
    return stack("settings",items,0)
end
local function home()
    -- Supported but temporarily unavailable controls keep their place under a veil.
    local function veiled(t,w,h,node,radius)
        if usable(t) then return node end
        return ui.Box{id="dim-"..t.id,width=w,height=h,node,
            ui.Box{id="veil",position="absolute",left=0,top=0,width=w,height=h,radius=radius or T.radii.medium,fill=ui.alpha("surface",0.6)}}
    end
    -- Rows (spacing and hairlines, no boxes) are for what has a level, a choice or its own page, under the section the
    -- registry names. Plain switches and actions (`quick`) share one block of buttons, so the overview fits without
    -- scrolling. Both keep the user's order. Notifications are the status row's bell.
    local sections={conn={},sound={},system={}}
    local quick={}
    for _,id in ipairs(order) do
        local t=reg.by_id[id]
        if t and supported(t) and t.id~="notifications" then
            local list=sections[t.group or "system"]
            if t.quick then
                local s=t.source and src[t.source] or {}
                local action=t.open and ui.action("cc.do","open:"..t.open) or s.press and act(t,"press") or s.toggle and act(t,"toggle")
                    or t.view and views[t.view] and ui.action("view.open",t.view) or nil
                local node,w=chip("tile-"..t.id,ui.tr(t.label),t.icon,action,t.kind=="toggle" and s.on==true,
                    t.id=="updates" and get("cc.updates") or nil,CHIP_H)
                table.insert(quick,{usable(t) and node or ui.Box{id="dim-"..t.id,width=w,height=CHIP_H,shrink=0,node,
                    ui.Box{id="veil",position="absolute",left=0,top=0,width=w,height=CHIP_H,radius=T.radii.full,fill=ui.alpha("surface",0.6)}},w})
            elseif t.kind=="slider" then
                table.insert(list,{ui.Column{id="row-"..t.id,width=INNER,height=ROW+1,gap=0,shrink=0,veiled(t,INNER,ROW,build_tile(t,INNER,ROW)),
                    ui.Box{id="rule",width=INNER,height=1,shrink=0,fill=RULE}},ROW+1})
            elseif t.kind=="segmented" or t.kind=="button" or t.kind=="toggle" then
                table.insert(list,{veiled(t,INNER,ROW+1,build_tile(t,INNER,ROW),0),ROW+1})
            end
        end
    end
    local items=window and {} or {{status_row(),HEAD}}
    if TABS then table.insert(items,tabs()) end
    local head=#items
    local any=false
    for _,g in ipairs({{"conn","bead.panel.control-group-connectivity"},{"sound","bead.panel.control-group-sound"},
        {"system","bead.panel.control-group-system"},{"quick","bead.panel.control-group-quick"}}) do
        local list=sections[g[1]]
        if g[1]=="quick" then
            list=#quick>0 and {{stack("quick",chip_lines(quick),TILE_GAP)}} or {}
        end
        if #list>0 then
            any=true
            local pad=#items==head and T.spacing.md or T.spacing.xl
            table.insert(items,{ui.Box{id="group-"..g[1],width=INNER,height=pad+22,padding_top=pad,shrink=0,
                ui.Text{id="title",text=ui.tr(g[2]),width=INNER,height=22,font_size=CAPTION,font_weight=600,color="onSurfaceVariant"}},pad+22})
            for _,item in ipairs(list) do table.insert(items,item) end
        end
    end
    if not any then
        table.insert(items,{ui.Text{id="empty",text=ui.tr("bead.panel.control-empty"),width=INNER,height=CAPTION*3,font_size=CAPTION,color="onSurfaceVariant"},CAPTION*3})
    end
    return stack("home",items,0)
end
local function row_button(id,icon,label,detail,action,sub)
    local ink=sub and "onSurfaceVariant" or "onSurface"
    local text_w=INNER-ROW-T.spacing.lg*2
    local lines={ui.Text{id=id.."-label",text=label,width=text_w,height=sub and 20 or 22,font_size=sub and CAPTION or BODY,color=ink}}
    if sub then lines[2]=ui.Text{id=id.."-sub",text=sub,width=text_w,height=18,font_size=CAPTION,color="onSurfaceVariant"} end
    return kit.Button{id=id,width=INNER,height=ROW,padding=0,radius=T.radii.medium,on_activate=action,aria_label=label,
        ui.Row{id=id.."-row",width=INNER,height=ROW,padding_left=T.spacing.md,gap=T.spacing.md,align="center",
            glyph(id.."-icon",icon,ink),ui.Column(table.move(lines,1,#lines,1,{id=id.."-text",width=text_w})),
            glyph(id.."-detail",detail,ink)}}
end
local function edit()
    local visible={}
    for _,id in ipairs(order) do
        local t=reg.by_id[id]
        if t and supported(t) then table.insert(visible,{id=id,label=ui.tr(t.label),icon=t.icon}) end
    end
    for _,item in ipairs(visible) do
        item.build=function(w,h)
            return ui.Row{id="item",width=w,height=h,padding_left=T.spacing.md,gap=T.spacing.md,align="center",
                glyph("handle","drag_indicator","onSurfaceVariant"),glyph("icon",item.icon,"primary"),
                ui.Text{id="label",text=item.label,width=w-h-T.spacing.md*2-2*(T.icons.large*4/3+2)-T.spacing.md*2,height=22,font_size=BODY,color="onSurface"}}
        end
    end
    local items={header(ui.tr("bead.panel.control-edit-title"),ui.action("page","home"),{
        kit.Button{id="reset",width=HEAD*2,height=HEAD,padding=0,radius=T.radii.full,fill="surfaceContainer",
            aria_label=ui.tr("bead.panel.control-reset"),on_activate=ui.action("reset",table.concat(defaults,",")),
            ui.Row{id="reset-row",width=HEAD*2,height=HEAD,align="center",justify="center",
                ui.Text{id="reset-label",text=ui.tr("bead.panel.control-reset"),width=HEAD*2-T.spacing.md,height=22,text_align="center",font_size=BODY,color="onSurface"}}}}),
        {ui.Text{id="hint",text=ui.tr("bead.panel.control-edit-hint"),width=INNER,height=CAPTION*3,font_size=CAPTION,color="onSurfaceVariant"},CAPTION*3}}
    if #visible>0 then
        table.insert(items,{kit.ReorderList{id="order",width=INNER,item_height=ROW,gap=GAP,items=visible,on_touch="touch",
            remove=function(item,h)
                return kit.IconButton{id="remove",text="close",aria_label=ui.tr("bead.panel.control-remove",{name=item.label}),width=h,height=h,
                    on_activate=ui.action("remove",item.id)}
            end},#visible*(ROW+GAP)-GAP})
    end
    table.insert(items,{row_button("add","add",ui.tr("bead.panel.control-add"),"chevron_right",ui.action("page","catalog")),ROW})
    local note=message()
    if note then table.insert(items,note) end
    return stack("edit",items)
end
local function catalog()
    local inside=present(order)
    local ready,waiting={},{}
    for _,t in ipairs(reg.tiles) do
        if not inside[t.id] then table.insert(usable(t) and ready or waiting,t) end
    end
    local items={header(ui.tr("bead.panel.control-add"),ui.action("page","edit"),nil,true)}
    for _,t in ipairs(ready) do
        local label=ui.tr(t.label)
        table.insert(items,{row_button("add-"..t.id,t.icon,label,"add",ui.action("add",t.id)),ROW})
    end
    if #waiting>0 then
        table.insert(items,{ui.Text{id="waiting",text=ui.tr("bead.panel.control-waiting"),width=INNER,height=24,font_size=BODY,color="onSurfaceVariant"},24})
        for _,t in ipairs(waiting) do
            table.insert(items,{row_button("wait-"..t.id,t.icon,ui.tr(t.label),"hourglass_empty",nil,ui.tr("bead.panel.control-needs",{contract=t.ask or t.id})),ROW})
        end
    end
    return stack("catalog",items)
end
local function notifications_page()
    local group,group_height=stack("notices",notices(0,true),T.spacing.md)
    local prefix,prefix_height=stack("detail",{
        header(ui.tr("bead.panel.control-notifications"),ui.action("page","home")),
        {group,group_height}},T.spacing.lg)
    local height=math.max(1,DOCK_H-TOP-PAD-HEAD_ROW)
    local list=require("bead.widgets.kit.virtual-list"){id="history-scroll",scroll=ui.bind("cc.scroll"),
        width=INNER,height=height,model=ui.bind("cc.notices"),key="id",row_height=NOTICE_H,gap=T.spacing.md,
        before=prefix,before_height=prefix_height,before_gap=#get("cc.notices")>0 and T.spacing.md or 0,render=notice_row}
    return list,height
end
-- The power button's page: the session menu's actions (inline confirmation for restart, log out and power
-- off, like the power dropdown) and the power mode tile.
local function session_page()
    local enabled=get("session.enabled") and not get("session.busy")
    local question,asking=get("session.confirm"),get("session.confirm_action")
    local entries={{"lock","bead.panel.session-lock","lock"},{"logout","bead.panel.session-logout","logout"},
        {"suspend","bead.panel.session-suspend","bedtime"},{"reboot","bead.panel.session-reboot","restart_alt"},
        {"shutdown","bead.panel.session-shutdown","power_settings_new"}}
    local tile_h=T.spacing.huge+T.spacing.sm
    local items={header(ui.tr("bead.panel.control-power-title"),ui.action("page","home"))}
    for _,entry in ipairs(entries) do
        local key,label=entry[1],ui.tr(entry[2])
        table.insert(items,{kit.ToggleTile{id="act-"..key,width=INNER,height=tile_h,icon=entry[3],label=label,on=asking==key,
            available=enabled or asking==key,aria_label=label,
            on_activate=enabled and (asking==key and ui.action("session.confirm") or ui.action("session.select",key)) or nil},tile_h})
    end
    if question~="" and asking~="" then
        local half=(INNER-2*T.spacing.md-T.spacing.sm)/2
        local label=question
        for _,entry in ipairs(entries) do if entry[1]==asking then label=ui.tr(entry[2]) end end
        table.insert(items,{kit.Card{id="confirmation",width=INNER,height=104,shrink=0,padding=T.spacing.md,gap=T.spacing.md,radius=T.radii.medium,
            ui.Text{id="question",text=question,width=INNER-2*T.spacing.md,height=28,font_size=T.text.title*4/3,color="onSurface"},
            ui.Row{id="buttons",width=INNER-2*T.spacing.md,height=40,gap=T.spacing.sm,
                kit.Button{id="cancel",width=half,height=40,padding=0,radius=T.radii.full,aria_label=ui.tr("bead.common.cancel"),on_activate=ui.action("session.cancel"),
                    ui.Row{id="cancel-row",width=half,height=40,align="center",justify="center",
                        ui.Text{id="cancel-label",text=ui.tr("bead.common.cancel"),width=half-T.spacing.md,height=22,text_align="center",font_size=BODY,color="onSurface"}}},
                kit.Button{id="confirm",width=half,height=40,padding=0,radius=T.radii.full,fill="primaryVivid",aria_label=question,on_activate=enabled and ui.action("session.confirm") or nil,
                    ui.Row{id="confirm-row",width=half,height=40,align="center",justify="center",
                        ui.Text{id="confirm-label",text=label,width=half-T.spacing.md,height=22,text_align="center",font_size=BODY,color="onPrimaryVivid"}}}}},104})
    end
    local mode=reg.by_id.battery
    if supported(mode) then table.insert(items,{build_tile(mode,INNER,reg.layout.sizes.half.height),reg.layout.sizes.half.height}) end
    local message=get("session.message")
    if message~="" then table.insert(items,{ui.Text{id="message",text=message,width=INNER,height=CAPTION*3,font_size=CAPTION,color="error"},CAPTION*3}) end
    return stack("detail",items,T.spacing.sm)
end
-- A typed time as "HH:MM": 9:30, 9.30, 930, 9 and 9:30 pm all count. Empty is the whole day; nil is no time.
local function clock_time(text)
    text=string.lower(string.gsub(text,"%s",""))
    if text=="" then return "" end
    local digits,half=string.match(text,"^([%d:%.]+)([ap]?m?)$")
    if not digits or half=="a" or half=="p" or half=="m" then return nil end
    local h,m=string.match(digits,"^(%d%d?)[:%.](%d%d)$")
    if not h then h,m=string.match(digits,"^(%d%d?)(%d%d)$") end
    if not h then h,m=string.match(digits,"^(%d%d?)$"),"0" end
    h,m=tonumber(h),tonumber(m)
    if not h or m>59 then return nil end
    if half~="" then
        if h<1 or h>12 then return nil end
        h=h%12+(half=="pm" and 12 or 0)
    end
    return h<=23 and string.format("%02d:%02d",h,m) or nil
end
-- The bar clock's page: the month (the Today card's grid at this width, its days buttons here) over the agenda, the
-- rows the dashboard's Today page lists. A chosen day shows its own events and the fields to add one; an event added
-- here opens in the same fields. The agenda list scrolls on its own when it outgrows the room.
local function calendar_page()
    local month_h=92+6*40
    local row_h,gap,FIELD=ROW,T.spacing.xs,HEAD+T.spacing.sm
    local day,id,writable=get("cc.event_day"),get("cc.event_id"),get("cc.agenda_writable")
    local today=get("calendar.today")
    local items={header(ui.tr("bead.panel.control-calendar"),ui.action("page","home")),
        {require("../dashboard/today/summary-calendar")(INNER,month_h,"calendar_pick"),month_h}}
    local heading=ui.Text{id="agenda-heading",text=day~="" and ui.bind("cc.event_day_name") or ui.tr("bead.dashboard.calendar-heading"),
        height=24,grow=1,shrink=1,font_size=BODY,font_weight=500,color="onSurface"}
    if day=="" and writable and today~="" then
        local label=ui.tr("bead.panel.calendar-add")
        local add,add_w=chip("event-new",label,"add",ui.action("calendar_pick",today),false,nil,HEAD)
        table.insert(items,{ui.Row{id="agenda-head",width=INNER,height=HEAD,align="center",gap=T.spacing.sm,heading,add},HEAD})
    else
        table.insert(items,{ui.Row{id="agenda-head",width=INNER,height=24,align="center",heading},24})
    end
    if day~="" and writable then
        local title=string.match(get("cc.event_title"),"^%s*(.-)%s*$")
        local time=clock_time(get("cc.event_time"))
        local ready=title~="" and time~=nil
        local save=ready and ui.action("cc.do","save:calendar:"..day.."|"..time.."|"..id.."|"..title) or nil
        local time_w=T.spacing.huge*3
        table.insert(items,{ui.Row{id="event-fields",width=INNER,height=FIELD,gap=T.spacing.sm,align="center",
            kit.TextInput{id="event-title",text=ui.bind("cc.event_title"),placeholder=ui.tr("bead.panel.calendar-event-title"),aria_label=ui.tr("bead.panel.calendar-event-title"),
                width=INNER-time_w-T.spacing.sm,height=FIELD,fill="surfaceContainer",radius=T.radii.full,padding_left=T.spacing.lg,autofocus=true,on_activate=save},
            kit.TextInput{id="event-time",text=ui.bind("cc.event_time"),placeholder=ui.tr("bead.panel.calendar-event-time"),aria_label=ui.tr("bead.panel.calendar-event-time"),
                width=time_w,height=FIELD,fill="surfaceContainer",radius=T.radii.full,padding_left=T.spacing.lg,on_activate=save}},FIELD})
        local hint=time==nil and ui.tr("bead.panel.calendar-event-time-invalid") or ui.tr("bead.panel.calendar-event-hint")
        local actions={id="event-actions",width=INNER,height=HEAD,gap=T.spacing.sm,align="center",
            ui.Text{id="event-hint",text=hint,height=18,grow=1,shrink=1,font_size=CAPTION,color=time==nil and "error" or "onSurfaceVariant"}}
        if id~="" then actions[#actions+1]=chip("event-delete",ui.tr("bead.panel.calendar-event-delete"),"delete",ui.action("cc.do","delete:calendar:"..id),false,nil,HEAD) end
        actions[#actions+1]=chip("event-save",ui.tr(id~="" and "bead.panel.calendar-event-save" or "bead.panel.calendar-event-add"),id~="" and "check" or "add",save,ready,nil,HEAD)
        table.insert(items,{ui.Row(actions),HEAD})
    end
    if get("cc.message")~="" then table.insert(items,message()) end
    local model=ui.bind("cc.agenda_shown")
    local count=ui.model_count(model)
    local note=get("cc.agenda_note")
    if note=="" and count==0 and day~="" then note=ui.tr("bead.panel.calendar-day-empty") end
    if note~="" then
        local line=kit.Paragraph{id="agenda-note",text=note,width=INNER,font_size=CAPTION,color="onSurfaceVariant"}
        table.insert(items,{line,line.props.height})
    end
    if count>0 then
        local used=TOP+PAD+HEAD_ROW+#items*GAP
        for _,item in ipairs(items) do used=used+item[2] end
        local list_h=math.min(count*(row_h+gap)-gap,math.max(row_h,DOCK_H-used))
        table.insert(items,{require("bead.widgets.kit.virtual-list"){id="agenda",model=model,key="id",scroll=ui.bind("cc.agenda_scroll"),
            width=INNER,height=list_h,row_height=row_h,gap=gap,render=function(item)
                local own=item.own~=nil and item.own~="" and writable
                local picked=own and item.own==id
                local text_w=INNER-T.spacing.md*2-(own and HEAD or 0)
                local lines=ui.Column{id="lines",width=text_w,height=40,gap=0,shrink=0,
                    ui.Text{id="title",text=item.label,width=text_w,height=22,font_size=BODY,color="onSurface"},
                    ui.Text{id="when",text=item.detail.."  "..item.value,width=text_w,height=18,font_size=CAPTION,color="onSurfaceVariant"}}
                local row={id="event",width=INNER,height=row_h,padding=0,padding_left=T.spacing.md,padding_right=T.spacing.md,align="center",shrink=0,
                    radius=T.radii.small,fill=picked and "surfaceContainerHighest" or "surfaceContainer",lines}
                if not own then return ui.Row(row) end
                row[#row+1]=ui.Row{id="edit",width=HEAD,height=HEAD,align="center",justify="end",glyph("edit-icon","edit","onSurfaceVariant",T.icons.medium*4/3)}
                row.direction,row.justify,row.hover_fill="row","start","surfaceContainerHigh"
                row.aria_label=ui.tr("bead.panel.calendar-event-edit",{title=item.label})
                row.on_activate=ui.action("calendar_edit",item.id)
                return kit.Button(row)
            end},list_h})
    end
    return stack("detail",items)
end
-- A status body reads stores the host projects with its page; one routed before that page is projected renders
-- nothing until the next projection instead of failing the whole panel (the error is logged).
local function embedded_body(path,w)
    local ok,node,h=pcall(function() return require(path)({width=w}) end)
    if ok then return node,h end
    print("CONTROL_BODY_ERROR "..path.." "..tostring(node))
    return ui.Box{id="pending",width=w,height=1},1
end
-- A page's own switch in its header, as on its overview row. Sound is on while the output is not muted.
local PAGE_SWITCH={network={"network.wifi","bead.panel.control-network"},bluetooth={"bluetooth.power","bead.panel.control-bluetooth"},
    audio={"audio.output","bead.panel.control-sound",muted=true}}
local function page_switch(id)
    local spec=PAGE_SWITCH[id]
    local s=spec and src[spec[1]]
    if not (s and s.toggle) then return nil end
    local on=s.on==true
    if spec.muted then on=not on end
    return kit.Switch{id="page-switch",checked=on,aria_label=ui.tr(spec[2]),on_activate=ui.action("cc.do","toggle:"..spec[1])}
end
local STATUS_PAGES={network=true,bluetooth=true,battery=true,audio=true,vpn=true}
local function detail()
    local id=detail_id
    if id=="session" then return session_page() end
    local dock={network={"../status/network-body","bead.panel.control-network"},
        bluetooth={"../status/bluetooth-body","bead.panel.control-bluetooth"},
        battery={"../status/battery-body","bead.panel.control-power-brightness"},
        audio={"../sound/body","bead.panel.control-sound"},
        vpn={"./vpn-body","bead.panel.control-vpn"}}
    if dock[id] then
        local node,height=embedded_body(dock[id][1],INNER)
        local items={header(ui.tr(dock[id][2]),ui.action("page","home"),{page_switch(id)}),{node,height}}
        if id=="battery" then
            for _,tile in ipairs({reg.by_id.brightness,reg.by_id.keyboard}) do
                if supported(tile) then
                    table.insert(items,{build_tile(tile,INNER,reg.layout.sizes.full.height,true),reg.layout.sizes.full.height})
                end
            end
        end
        return stack("detail",items,T.spacing.lg)
    end
    if id=="calendar" then return calendar_page() end
    if id=="notifications" or id=="dnd" then return notifications_page() end
    if id=="updates" then
        -- The status popout's data (`cc.updates_*`): summary, checked line, health note and the package list.
        local items={header(ui.tr("bead.panel.control-updates"),ui.action("page","home")),
            {ui.Text{id="updates-summary",text=ui.bind("cc.updates_summary"),width=INNER,height=BODY*1.5,font_size=BODY,color="onSurface"},BODY*1.5},
            {ui.Text{id="updates-checked",text=ui.bind("cc.updates_checked"),width=INNER,height=CAPTION*1.5,font_size=CAPTION,color="onSurfaceVariant"},CAPTION*1.5}}
        local health=get("cc.updates_health")
        if health~="" then
            local note=kit.Paragraph{id="updates-health",text=health,width=INNER,font_size=CAPTION,color="onSurfaceVariant"}
            table.insert(items,{note,note.props.height})
        end
        local button_height=T.spacing.xxl+T.spacing.md
        local buttons={ui.Row{id="updates-actions",width=INNER,height=button_height,gap=T.spacing.sm,
            kit.ActionButton{id="updates-now",label=ui.tr("bead.panel.updates-open"),primary=true,
                on_activate=get("cc.updates_can_open") and ui.action("cc.do","open:updates") or nil,height=button_height},
            kit.ActionButton{id="updates-check",label=ui.tr("bead.panel.updates-check"),
                on_activate=get("cc.updates_can_refresh") and ui.action("cc.do","press:updates.refresh") or nil,height=button_height}},button_height}
        local system={row_button("updates-open","system_update",ui.tr("bead.panel.control-updates-open"),"chevron_right",ui.action("view.open","dashboard-system")),ROW}
        local model=ui.bind("cc.updates_packages")
        local count=ui.model_count(model)
        if count>0 then
            local row_h,gap=ROW,T.spacing.xs
            local used=TOP+PAD+HEAD_ROW+(#items+3)*GAP+buttons[2]+system[2]
            for _,item in ipairs(items) do used=used+item[2] end
            local fit=DOCK_H-used
            local list_h=math.min(count*(row_h+gap)-gap,math.max(row_h,fit))
            table.insert(items,{require("bead.widgets.kit.virtual-list"){id="updates-packages",model=model,key="id",scroll=ui.bind("cc.updates_scroll"),
                width=INNER,height=list_h,row_height=row_h,gap=gap,render=function(item)
                    return ui.Column{id="package",width=INNER,height=row_h,padding_left=T.spacing.md,gap=0,justify="center",shrink=0,
                        radius=T.radii.small,fill="surfaceContainer",
                        ui.Text{id="name",text=item.name,width=INNER-T.spacing.md*2,height=22,font_size=BODY,color="onSurface"},
                        ui.Text{id="versions",text=item.old.." → "..item.new,width=INNER-T.spacing.md*2,height=18,font_size=CAPTION,color="onSurfaceVariant"}}
                end},list_h})
        end
        table.insert(items,buttons)
        table.insert(items,system)
        return stack("detail",items)
    end
    -- 0280: an unknown or empty id (a remembered or routed page) is the overview, never a bare back row.
    return home()
end
local body,content,children
if popup then
    local items=notices(0,false)
    local heading=table.remove(items,1)
    local prefix,prefix_height=stack("history",items,GAP)
    local count=#get("cc.notices")
    local prefix_gap=prefix_height>0 and count>0 and GAP or 0
    local list_height=prefix_height+prefix_gap+math.max(0,count*(NOTICE_H+GAP)-GAP)
    -- Keep DND/Clear visible; construct only the viewport's retained cards.
    local available=math.max(0,math.min(10*ROW,max-TOP-PAD-heading[2]-GAP))
    local visible=math.min(available,list_height)
    local list=require("bead.widgets.kit.virtual-list"){id="scroll",scroll=ui.bind("cc.scroll"),
        width=INNER,height=visible,model=ui.bind("cc.notices"),key="id",row_height=NOTICE_H,gap=GAP,
        before=prefix,before_height=prefix_height,before_gap=prefix_gap,render=notice_row}
    body,content=stack("history-content",{heading,{list,visible}},GAP)
elseif page=="edit" then body,content=edit()
elseif page=="catalog" then body,content=catalog()
elseif page=="detail" then body,content=detail()
elseif page=="settings" and TABS then body,content=settings_page()
else body,content=home() end
-- D16: "ease" is the kit's EaseOut, the closest curve to the review's out-cubic open / in-cubic close until the
-- named easing tokens land (Bead B0263); D5 retargets the peek into this surface.
-- 0280: the dock keeps one height on every page. Its body is its hit region, so a body that shrank under
-- the pointer handed it to the click-outside catcher and the hover close fired. Long pages scroll inside.
-- A status page's body is always inside `scroll` (one id shape, which the host's Wi-Fi form focus names:
-- `cc.detail_focus_prefix`); any body longer than the room scrolls.
local height=popup and math.min(max,content+TOP+PAD) or DOCK_H
local inner,inner_height=body,content
if content+TOP+PAD+HEAD_ROW>height then inner_height=height-TOP-PAD-HEAD_ROW end
if inner_height<content or (page=="detail" and STATUS_PAGES[detail_id]) then
    inner=ui.Scroll{id="scroll",scrollbar=false,scroll=ui.bind("cc.scroll"),width=INNER,height=inner_height,body}
end
if wide then
    -- A page change (every one alternates `cc.flip`) slides the new page in from the right: 28 px over 220 ms.
    local flip=get("cc.flip")
    local offset=math.floor(28*math.abs(flip-ui.animate("cc.slide",flip,.22,"out-cubic"))+.5)
    if offset>0 then inner=ui.Column{id="slide",width=INNER,height=inner_height,padding_left=offset,shrink=0,inner} end
end
children={inner}
if HEAD_ROW>0 then table.insert(children,1,page=="home" and status_row() or Header.Header{width=INNER,title=ui.tr("bead.panel.control-window-title"),edge="right"}) end
-- The sheet slides in its whole width from the right edge, no fade (the AI sidebar's card, and the cold fallback it replaces mid-slide); the duration is the panel profile's, panel views author none.
-- Docked: the frame drawer (fillets come from the chrome); window: flush and square, the compositor draws the border.
local panel={id="control-center",edge=get("view.edge"),open=ui.bind("panel.open"),fade=false,reveal=true,
    width=W,height=height,padding=PAD,padding_top=TOP,
    gap=GAP,radius=window and 0 or T.radii.medium,fill="surface",
    -- Lacquer sheet (locked 2026-11-17): a 1 px rim, a lit top edge and a short contact shadow on the floating card.
    border_width=sheet and 1 or nil,border_color=sheet and ui.alpha("onSurface",.05) or nil,shadow=sheet and {blur=4,spread=0,dy=1,alpha=.6} or nil}
-- A window has no shadow either (a Panel's default): the buffer is exactly the window.
if window then panel.shadow=false end
for _,child in ipairs(children) do table.insert(panel,child) end
if sheet then table.insert(panel,ui.Box{id="lit-edge",position="absolute",left=T.radii.medium*.6,right=T.radii.medium*.6,top=0,height=1,fill=ui.alpha("surfaceBright",.6)}) end
return kit.Panel(panel)
