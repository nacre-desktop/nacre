-- SPDX-License-Identifier: GPL-3.0-only
-- The content-packed preset retains the QML bar's fractional-pixel geometry.
local function instance(iid,widget,host,region,start,settings)
    return {iid=iid,widget=widget,host=host,slot={region=region,start=start,span=1},settings=settings or {}}
end
-- Panel-apps D.1 (owner 2026-12-11): every status button is its own module. Neighbours share one pill when drawn
-- (registry.luau), so the default is today's bar: the status pill at the right, then power (D1, spec 0237). Saved
-- layouts holding the old pill container are split on load (widgets.rs).
local function stock()
    return {
        instance("launcher","launcher","top_bar","left",0,{icon="nacre",custom_path="",action="launcher",route=""}),
        instance("workspaces","workspaces","top_bar","left",1),
        instance("title","title","top_bar","centre",0),
        instance("recorder","recorder","top_bar","right",0),
        instance("updates","updates","top_bar","right",1),
        instance("sound","sound","top_bar","right",2),
        instance("wifi","wifi","top_bar","right",3),
        instance("bluetooth","bluetooth","top_bar","right",4),
        instance("battery","battery","top_bar","right",5),
        instance("notifications","notifications","top_bar","right",6),
        instance("clock","clock","top_bar","right",7),
        instance("power","power","top_bar","right",8),
    }
end
return function(width, selected_modules, source_document)
    local tiles=math.max(6,math.floor((width or 1920)/32+.5))
    local document=source_document or {version=1,preset="Nacre default",hosts={top_bar={tiles=tiles,mode="content",regions={left={start=0,span=tiles},centre={start=0,span=tiles},right={start=0,span=tiles}},instances=stock()}}}
    if type(selected_modules)~="table" or #selected_modules==0 then
        return document
    end
    -- Settings > Top bar: the list shows the stock modules, and listing one shows it. Only `at`, a module's place in
    -- the saved order (`desktop.moduleOrder`, written once Settings moves one), places them: those before the window
    -- title sit left of it, the rest right of it (without the title each keeps its side). The list's own order never
    -- does (an older shell appended a module shown again), so without a changed order every saved place stays. Other
    -- saved widgets keep their places, and the bar packs everything in order (registry.normalise).
    local home={}
    for _,item in stock() do home[item.iid]=item.slot.region end
    -- The stop button has no switch: it shows while recording whatever the list holds (older lists never name it).
    home.recorder=nil
    local order={}
    for _,item in ipairs(selected_modules) do
        if type(item)=="table" and type(item.id)=="string" and home[item.id] then
            order[item.id]=tonumber(item.at) or false
        end
    end
    local reordered,last=false,0
    for _,item in stock() do
        local at=order[item.iid]
        if at then reordered=reordered or at<last; last=at end
    end
    local function shown(item) return not home[item.iid] or order[item.iid]~=nil end
    -- Shallow copies only (store tables cannot be table.clone'd); the saved document is never mutated.
    local function copy(source)
        local out={}
        for key,value in source do out[key]=value end
        return out
    end
    local result=copy(document)
    result.hosts=copy(document.hosts)
    local host=copy(document.hosts.top_bar)
    result.hosts.top_bar=host
    host.instances={}
    for _,item in ipairs(document.hosts.top_bar.instances) do
        if home[item.iid] then
            -- A module a drag placed (an offset) stays where it was dropped.
            local dropped=type(item.slot)=="table" and item.slot.offset~=nil
            if order[item.iid]~=nil and (dropped or not (reordered and order[item.iid])) then
                table.insert(host.instances,item)
            elseif order[item.iid] then
                local placed=copy(item)
                local region=item.iid=="title" and "centre"
                    or order.title and (order[item.iid]<order.title and "left" or "right")
                    or home[item.iid]
                placed.slot={region=region,start=order[item.iid],span=1}
                table.insert(host.instances,placed)
            end
        elseif type(item.children)=="table" and #item.children>0 then
            local kept=copy(item)
            kept.children={}
            for _,child in ipairs(item.children) do
                if shown(child) then table.insert(kept.children,child) end
            end
            if #kept.children>0 then table.insert(host.instances,kept) end
        else
            table.insert(host.instances,item)
        end
    end
    return result
end
