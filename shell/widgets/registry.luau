-- SPDX-License-Identifier: GPL-3.0-only
-- Shell-owned catalogue and versioned layout. Validation never rewrites the document.
local registry={}
local context=require("context")
local ui,kit=context.ui,context.kit
local ids={"launcher","workspaces","title","pill","recorder","sound","wifi","bluetooth","battery","notifications","clock","power","media","media-strip","weather","calendar","system"}
local function integer(n,lo,hi)
    return type(n)=="number" and n%1==0 and n>=lo and n<=hi
end
local function finite(n,lo,hi)
    return type(n)=="number" and n==n and n>=lo and n<=hi
end
local function settings(schema,values)
    assert(type(values)=="table","widget settings must be an object")
    for key,value in values do
        local field=schema[key]
        -- A newer package may add keys; preserve them without interpreting them.
        if field then
            local kind=field.type
            if kind=="choice" then
                assert(table.find(field.options,value),"invalid widget choice: "..key)
            elseif kind=="toggle" then assert(type(value)=="boolean","invalid widget toggle: "..key)
            elseif kind=="number" or kind=="slider" then
                assert(type(value)=="number" and value==value and value>=field.min and value<=field.max,"invalid widget number: "..key)
            else assert(type(value)=="string" and #value<=4096,"invalid widget text: "..key) end
        end
    end
end
local install_variants=require("bead.widgets.forms").install
local measured_width=require("bead.widgets.measure").width
local translations={
    battery={title="bead.widgets.battery-title",description="bead.widgets.battery-description"},
    bluetooth={title="bead.widgets.bluetooth-title",description="bead.widgets.bluetooth-description"},
    calendar={title="bead.widgets.calendar-title",description="bead.widgets.calendar-description"},
    clock={title="bead.widgets.clock-title",description="bead.widgets.clock-description"},
    launcher={title="bead.widgets.launcher-title",description="bead.widgets.launcher-description"},
    media={title="bead.widgets.media-title",description="bead.widgets.media-description"},
    ["media-strip"]={title="bead.widgets.media-strip-title",description="bead.widgets.media-strip-description"},
    notifications={title="bead.widgets.notifications-title",description="bead.widgets.notifications-description"},
    pill={title="bead.widgets.pill-title",description="bead.widgets.pill-description"},
    power={title="bead.widgets.power-title",description="bead.widgets.power-description"},
    recorder={title="bead.widgets.recorder-title",description="bead.widgets.recorder-description"},
    sound={title="bead.widgets.sound-title",description="bead.widgets.sound-description"},
    system={title="bead.widgets.system-title",description="bead.widgets.system-description"},
    title={title="bead.widgets.window-title",description="bead.widgets.window-title-description"},
    weather={title="bead.widgets.weather-title",description="bead.widgets.weather-description"},
    wifi={title="bead.widgets.wifi-title",description="bead.widgets.wifi-description"},
    workspaces={title="bead.widgets.workspaces-title",description="bead.widgets.workspaces-description"},
}
local function validate_style(package,item,placement,span)
    local form=package.forms[placement]
    assert(form,"widget "..package.id.." has no "..placement.." form")
    local name=item.style
    if type(name)~="string" or name=="" then
        name=form.legacy_style_setting and (item.settings or {})[form.legacy_style_setting]
    end
    if type(name)~="string" or name=="" then name=form.default_style end
    local style=form.styles[name]
    assert(style,"unknown "..placement.." style "..tostring(name).." for "..package.id)
    if span then
        assert(span>=style.min_span and span<=style.max_span,"widget span outside selected form style")
    end
    return style
end
local function install(id,package,accent)
    package.accent_role=accent
    package.settings.colour_role={type="choice",options={"primary","secondary","tertiary","neutral"},
        segmented=true,label=ui.tr("bead.widgets.colour")}
    package.defaults.colour_role=package.accent_role
    if table.find({"updates","sound","wifi","bluetooth","battery","notifications","clock","power"},id) then
        package.settings.dropdown_trigger={type="choice",options={"default","click","hover"}}
        package.defaults.dropdown_trigger="default"
    end
    install_variants(package,ui)
    assert(package.id==id and type(package.title)=="string" and type(package.icon)=="string" and type(package.category)=="string","invalid widget identity: "..id)
    assert(type(package.data)=="table" and type(package.data.topics)=="table" and type(package.data.actions)=="table","invalid widget data: "..id)
    assert(type(package.settings)=="table" and type(package.defaults)=="table" and type(package.budget)=="table","invalid widget metadata: "..id)
    assert(integer(package.budget.fps_active,0,120) and integer(package.budget.fps_idle,0,120) and type(package.budget.pause_on)=="table","invalid widget budget: "..id)
    assert(type(package.variants)=="table" and package.variants.bar,"missing bar variant: "..id)
    local kinds={toggle=true,choice=true,slider=true,number=true,color=true,text=true,icon=true,action=true}
    for key,field in package.settings do
        assert(type(key)=="string" and type(field)=="table" and kinds[field.type],"invalid widget settings schema: "..id)
        if field.type=="choice" then
            assert(type(field.options)=="table" and #field.options>0,"invalid widget choices: "..id)
        elseif field.type=="slider" or field.type=="number" then
            assert(type(field.min)=="number" and type(field.max)=="number" and field.min<=field.max,"invalid widget range: "..id)
        end
    end
    settings(package.settings,package.defaults)
    registry[id]=package
end
for _,id in ids do
    local package=require(id.."/widget")
    package.title=ui.tr(translations[id].title)
    package.description=ui.tr(translations[id].description)
    install(id,package,({clock="tertiary",sound="secondary",wifi="secondary"})[id] or "primary")
end
-- Plugins (spec 0203). The generated index lists every discovered plugin; active ones
-- register here like built-ins. Permanent failures switch a plugin off; budget
-- overruns escape through plugin_fault to the host's last-good/retry path.
local index=require("../plugins/index")
local plugins=index.plugins or {}
local app_api={context=context,measure=require("bead.widgets.measure"),visual=require("desktop-visuals")}
local plugin_widgets={}
for _,entry in plugins do
    if not entry.loaded then continue end
    for _,widget in entry.widgets do
        local ok,problem=pcall(function()
            local factory=require("../"..widget.module)
            assert(type(factory)=="function","plugin entry must return a factory function")
            local package=factory({ui=ui,kit=kit,plugin={id=entry.id,settings=table.clone(entry.values)},app=app_api})
            assert(type(package)=="table" and package.id==widget.id,"plugin widget must have id "..widget.id)
            assert(registry[widget.id]==nil,"widget id "..widget.id.." is already registered")
            package.plugin=entry.id
            package.title=widget.title_id~="" and ui.tr(widget.title_id) or entry.name
            package.description=widget.description_id~="" and ui.tr(widget.description_id) or entry.description
            package.settings=package.settings or {}
            package.defaults=package.defaults or {}
            for key,field in entry.settings or {} do
                package.settings[key]={type=field.type,label=field.label,options=field.options,min=field.min,max=field.max,step=field.step}
                package.defaults[key]=entry.values[key]
            end
            install(widget.id,package,widget.accent)
            table.insert(plugin_widgets,widget.id)
        end)
        if not ok then
            entry.loaded=false
            entry.error=tostring(problem)
            if registry[widget.id] and registry[widget.id].plugin==entry.id then registry[widget.id]=nil end
            ui.plugin_fault(entry.id,entry.error)
        end
    end
end
local M={catalogue=registry,default=require("default"),
    plugins={list=plugins,widgets=plugin_widgets,notice=index.notice or "",user_dir=index.user_dir or false}}
function M.validate(document)
    assert(type(document)=="table" and document.version==1,"unsupported widget layout version")
    assert(type(document.preset)=="string" and type(document.hosts)=="table","invalid widget layout")
    assert(document.dropdown_trigger==nil or document.dropdown_trigger=="click" or document.dropdown_trigger=="hover","invalid default dropdown trigger")
    assert(document.hosts.top_bar,"widget layout needs top_bar")
    local seen,count={},0
    local function claim(item,host,placement)
        count+=1
        assert(count<=128 and type(item)=="table","too many widgets")
        assert(type(item.iid)=="string" and #item.iid>0 and #item.iid<=128 and not seen[item.iid],"duplicate or invalid widget iid")
        seen[item.iid]=true
        assert(type(item.widget)=="string" and #item.widget>0 and #item.widget<=128 and item.host==host,"invalid widget host or id")
        local package=registry[item.widget]
        if package then
            settings(package.settings,item.settings or {})
            validate_style(package,item,placement)
            assert(not item.children or item.widget=="pill","only a pill accepts children")
        end
        return package
    end
    local function instances(list,host,tiles,depth)
        assert(depth<=8 and type(list)=="table" and #list<=128,"invalid widget children")
        local occupied={left={},centre={},right={}}
        for _,item in list do
            local package=claim(item,host,"bar")
            local slot=item.slot
            assert(type(slot)=="table" and occupied[slot.region] and integer(slot.start,0,tiles-1) and integer(slot.span,1,tiles) and slot.start+slot.span<=tiles
                and (slot.offset==nil or depth==0 and host=="top_bar" and finite(slot.offset,-20000,20000)),"invalid widget slot")
            for tile=slot.start,slot.start+slot.span-1 do
                assert(not occupied[slot.region][tile],"overlapping widget slots")
                occupied[slot.region][tile]=true
            end
            if package then validate_style(package,item,"bar",slot.span) end
            -- Unknown packages and their opaque settings/children survive round trips.
            if item.children then instances(item.children,item.iid,tiles,depth+1) end
        end
    end
    local function canvas_instances(list,host,width,height,depth)
        assert(depth<=8 and type(list)=="table" and #list<=128,"invalid canvas children")
        for _,item in list do
            local package=claim(item,host,"desktop")
            local slot=item.slot
            assert(type(slot)=="table" and finite(slot.x,0,20000) and finite(slot.y,0,20000)
                and finite(slot.w,0.000001,20000) and finite(slot.h,0.000001,20000)
                and slot.x+slot.w<=width and slot.y+slot.h<=height,"invalid canvas slot")
            if package then validate_style(package,item,"desktop",slot.w) end
            if item.children then instances(item.children,item.iid,document.hosts.top_bar.tiles,depth+1) end
        end
    end
    for host,layout in document.hosts do
        assert(type(host)=="string" and type(layout)=="table","invalid widget host")
        if host=="canvas" then
            assert(finite(layout.width,1,20000) and finite(layout.height,1,20000),"invalid canvas dimensions")
            canvas_instances(layout.instances,"canvas",layout.width,layout.height,0)
        else
        assert(integer(layout.tiles,1,4096),"invalid widget host")
        assert(layout.mode==nil or layout.mode=="content" or layout.mode=="tiles","invalid widget host mode")
        assert(type(layout.regions)=="table","invalid widget regions")
        if host=="top_bar" then
            assert(layout.regions.left and layout.regions.centre and layout.regions.right,"top_bar needs left/centre/right regions")
        end
        for name,region in layout.regions do
            assert((name=="left" or name=="centre" or name=="right") and type(region)=="table" and integer(region.start,0,layout.tiles-1) and integer(region.span,1,layout.tiles-region.start),"invalid widget region")
        end
        instances(layout.instances,host,layout.tiles,0)
        for _,item in layout.instances do
            local region=layout.regions[item.slot.region]
            assert(region and item.slot.start+item.slot.span<=region.span,"widget slot exceeds region")
        end
        end
    end
    return document
end
-- B0198: the bar is order-based. Any saved layout (including one broken by an
-- older drag) is repaired into one canonical form: natural content packing, full
-- regions, contiguous starts in saved order and spans from the selected form.
local placement=require("bead.widgets.placement")({
    region_rank={left=1,centre=2,right=3},default_region="centre",
    span=function(item)
        local package=registry[item.widget]
        local form=package and package.forms[item.host=="canvas" and "desktop" or "bar"]
        if not form then return math.max(1,math.floor(tonumber(item.slot and item.slot.span) or 1)) end
        local name=item.style
        if type(name)~="string" or not form.styles[name] then name=form.default_style end
        return form.styles[name].min_span
    end,
    keep_children=function(item) return type(item.children)=="table" and (not registry[item.widget] or item.widget=="pill") end,
})
local pack=placement.pack
local copy=placement.copy
-- Documents this module already normalised (the bar normalises once per build).
local normalised=setmetatable({},{__mode="k"})
function M.normalise(document)
    if normalised[document] then return document end
    if type(document)~="table" or type(document.hosts)~="table" or type(document.hosts.top_bar)~="table" then return document end
    local doc=copy(document)
    local bar=doc.hosts.top_bar
    local tiles=integer(bar.tiles,6,4096) and bar.tiles or 60
    bar.tiles=tiles
    bar.mode="content"
    bar.regions={left={start=0,span=tiles},centre={start=0,span=tiles},right={start=0,span=tiles}}
    if type(bar.instances)=="table" then pack(bar.instances,true) end
    local canvas=doc.hosts.canvas
    if type(canvas)=="table" and type(canvas.instances)=="table" then
        for _,item in canvas.instances do
            if type(item)=="table" and (type(item.children)~="table" or item.widget~="pill") then item.children=nil end
            local slot=type(item)=="table" and item.slot
            if type(slot)=="table" and finite(canvas.width,1,20000) and finite(canvas.height,1,20000)
                and finite(slot.w,0.000001,canvas.width) and finite(slot.h,0.000001,canvas.height) then
                slot.x=math.clamp(tonumber(slot.x) or 0,0,canvas.width-slot.w)
                slot.y=math.clamp(tonumber(slot.y) or 0,0,canvas.height-slot.h)
            end
        end
    end
    -- Saved bar placements mirror the live item, or keep a form-sized slot for later.
    local live={}
    local function index(items)
        if type(items)~="table" then return end
        for _,item in items do
            if type(item)=="table" then live[item.group or item.iid]=item; index(item.children) end
        end
    end
    if type(bar.instances)=="table" then index(bar.instances) end
    for group,state in type(doc.widgets)=="table" and doc.widgets or {} do
        local form=type(state)=="table" and type(state.forms)=="table" and state.forms.bar or nil
        local placement=type(form)=="table" and form.placement
        local item=live[group]
        if type(placement)=="table" then
            if item and item.host~="canvas" then
                form.placement={host=item.host,slot=copy(item.slot)}
            elseif type(placement.slot)=="table" then
                placement.slot.span=1
            end
        end
    end
    normalised[doc]=true
    return doc
end
-- Project the shared saved layout onto this output without changing its source.
-- Content rows pack naturally; spans only need to fit the output's tiles.
function M.project(document,width)
    assert(type(width)=="number" and width==width and width>0 and width<math.huge,"invalid widget projection width")
    local projected=M.normalise(document)
    local bar=projected.hosts.top_bar
    local tiles=math.max(6,math.min(4096,math.floor(width/32+.5)))
    for _,item in bar.instances do tiles=math.max(tiles,item.slot.start+item.slot.span) end
    bar.tiles=tiles
    for _,region in bar.regions do region.start=0; region.span=tiles end
    M.validate(projected)
    return projected
end
-- B0211: placement along the bar. A widget whose slot has an `offset` stands exactly there:
-- `region` is its anchor (left/right: px from that output edge to its near edge; centre: px from
-- the output centre to its own centre). Widgets without one keep the packed row of their side,
-- so saved layouts load with unchanged pixels. The title stays at the true centre: placed
-- neighbours only narrow it, and older centre neighbours sit beside its widest band.
function M.bar_regions(layout)
    local regions={}
    for name,region in layout.regions do regions[name]=table.clone(region) end
    -- Islands: 6 px before the icon = the 1 px island padding + the workspace capsule's 5 px after the last pearl.
    -- The framed bar: 16 to 17 px from the edge to the logo, the logo to the stack name and the name to the first pearl
    -- (owner 2027-01-02). Here that is 5 px + the capsule's 5 + the name's 6.
    regions.left.props=context.island{id="left",height=34,gap=context.islands and 4 or 5,shrink=1,align="center",radius=context.islands and 17 or nil,
        padding_left=context.islands and 6 or nil,padding_right=context.islands and 1 or nil}
    regions.centre.inline=true
    -- The right strip (tray, status icons, power): islands keep t.power_gap between them; the bare framed bar packs
    -- them flush, as every icon carries its own 7 px side padding (equal gaps all along, owner 2026-12-13).
    regions.right.props={id="right",height=34,gap=context.islands and context.t.power_gap or 0,shrink=0,align="center"}
    return regions
end
local function title_reserve(item)
    local package=registry[item.widget]
    local style=package and package.forms.bar.styles[item.style or package.forms.bar.default_style]
    local settings=table.clone(package and package.defaults or {})
    for key,value in item.settings or {} do settings[key]=value end
    return style and style.reserve_width and style.reserve_width(settings) or 0
end
-- Panel-apps D.1 (owner pick 2026-12-11, "share pill"): status modules next to each other on the bar share one pill,
-- and one on its own gets its own small pill; placed ones share it when they stand at the same offset. Only the
-- drawing groups them (the layout keeps the modules), so a moved module regroups at once. Others never join.
local status_modules={recorder=true,updates=true,sound=true,wifi=true,bluetooth=true,battery=true,notifications=true,clock=true}
local function grouped(items,together,count)
    local out,run={},nil
    for _,item in items do
        if status_modules[item.widget] and item.host=="top_bar" then
            if not (run and together(run.children[#run.children],item)) then
                count[1]+=1
                run={iid=count[1]==1 and "status-pill" or "status-pill-"..item.iid,widget="pill",host="top_bar",
                    slot=item.slot,settings={},children={},status_group=true}
                table.insert(out,run)
            end
            table.insert(run.children,item)
        else
            run=nil
            table.insert(out,item)
        end
    end
    return out
end
local function same_side(a,b) return a.slot.region==b.slot.region end
local function same_place(a,b) return a.slot.region==b.slot.region and a.slot.offset==b.slot.offset end
-- Splits `layout.instances` into the Host's packed rows and absolutely placed nodes.
function M.bar_layout(layout,render,width)
    local gap=context.t.status_gap or 12
    local flow,placed,before,after={},{},{},{}
    local title
    local count={0}
    for _,item in layout.instances do
        if item.widget=="title" and item.slot.region=="centre" and item.slot.offset==nil then title=item end
        -- A saved pill that kept the name (it also holds another widget, widgets.rs) keeps it to itself.
        if item.iid=="status-pill" then count[1]=1 end
    end
    for _,item in layout.instances do
        if type(item.slot.offset)=="number" then table.insert(placed,item)
        elseif item.slot.region=="centre" and item~=title then
            table.insert(title and item.slot.start<title.slot.start and before or after,item)
        else table.insert(flow,item) end
    end
    flow=grouped(flow,same_side,count)
    placed=grouped(placed,same_place,count)
    before=grouped(before,same_side,count)
    after=grouped(after,same_side,count)
    local nodes={}
    local room=math.huge
    local right_edge -- far edge (px from the right) of the placed right-hand widgets, for the status extras' own slot
    local function variant(item)
        local package=registry[item.widget]
        return package and package.variants.bar
    end
    for _,item in placed do
        local chosen=variant(item)
        local node=chosen and render(item,chosen)
        if node then
            local offset,w=item.slot.offset,measured_width(node,0)
            local box={id="placed-"..item.iid,position="absolute",top=0,height="100%",align="center",node}
            if item.slot.region=="left" then
                box.left=offset
                room=math.min(room,width/2-(offset+w))
            elseif item.slot.region=="right" then
                box.right=offset
                right_edge=math.max(right_edge or 0,offset+w)
                room=math.min(room,width/2-(offset+w))
            else
                box.left=0; box.width=width; box.justify="center"
                box.padding_left=math.max(0,2*offset); box.padding_right=math.max(0,-2*offset)
                room=math.min(room,math.abs(offset)-w/2)
            end
            table.insert(nodes,ui.Row(box))
        end
    end
    local reserve=title and title_reserve(title) or 0
    local half=reserve/2+gap
    for _,side in {{"before",before},{"after",after}} do
        if #side[2]>0 then
            local row={id="beside-title-"..side[1],position="absolute",top=0,height="100%",align="center",gap=gap}
            if side[1]=="before" then row.right=width/2+half else row.left=width/2+half end
            for _,item in side[2] do
                local chosen=variant(item)
                local node=chosen and render(item,chosen)
                if node then table.insert(row,node) end
            end
            table.insert(nodes,ui.Row(row))
        end
    end
    -- Placed neighbours narrow the title (only when they reach its widest band) instead of moving it.
    room=2*(room-gap)
    layout.title_room=room<reserve and math.max(0,room) or nil
    return flow,nodes,right_edge and right_edge+gap
end
function M.renderer(document)
    M.validate(document)
    local copies={}
    local bar_layout=document.hosts.top_bar
    local render
    render=function(item,variant)
        local package=registry[item.widget]
        local values=table.clone(package.defaults)
        for key,value in item.settings or {} do values[key]=value end
        local editing=require("context").ui.resolve_for_check(require("context").ui.bind("widgets.editing"))
        local host=document.hosts[item.host]
        local node=variant.render({instance=item,catalogue=registry,render=render,editing=editing,
            local_layout=item.host=="top_bar" and (item.slot.offset~=nil or item.slot.region=="centre" and item.widget~="title"),
            available_width=item.widget=="title" and bar_layout and bar_layout.title_room or nil},values,{})
        if not node then return nil end
        -- A status group's pill is drawing only: its modules drag and edit on their own.
        local group=item.status_group==true
        if not group then node=require("dragging").attach(document,item,node) end
        if item.widget=="pill" and item.host=="top_bar" and host and node.props then
            local props=node.props
            -- An empty pill stays a visible drop target as wide as it is tall.
            local natural=math.max(measured_width(node,0),require("context").t.pill_height)
            -- B0198: set, not animated: a right-anchored pill shrinking over several frames
            -- left stale copies of itself in the bar (partial damage) mid-drag.
            if natural>0 then props.width=natural end
            props.clip_children=true
            node.props=props
        end
        -- B0208 edit mode: a click on a placed widget opens that instance's settings in the
        -- Widgets app instead of its dropdown or action.
        local inspect=editing and item.widget~="pill" and require("editing").inspect(item) or nil
        -- Dropdown identity follows the instance, including copies and moves out of pills.
        local function own(child)
            local p=child.props or {}
            local action=p.on_activate
            if inspect and action then
                p.on_activate=inspect
            elseif action and (action.name=="status.pill.open" or
                (action.name=="view.open" and (item.widget=="clock" or item.widget=="power"))) then
                local trigger=values.dropdown_trigger
                if trigger==nil or trigger=="default" then trigger=document.dropdown_trigger or "click" end
                p.on_activate={name="status.pill.open",argument={{iid=item.iid,view=action.argument,trigger=trigger,host=item.host}}}
            end
            for _,nested in child.children or {} do own(nested) end
        end
        if item.widget~="pill" then own(node) end
        if editing and not group then node=require("editing").decorate(document,item,node) end
        -- Preserve historic IDs for the first copy; additional copies get stable scopes.
        if copies[item.widget] then node.scope="widget."..item.iid.."." end
        copies[item.widget]=true
        return node
    end
    return render
end
return M
