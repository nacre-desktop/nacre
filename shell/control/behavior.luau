-- SPDX-License-Identifier: GPL-3.0-only
-- Control-center stores. The host projects `cc.src` (data sources), `cc.views` (panels it can open), `cc.saved`
-- (the stored tile order), `cc.writable`, `cc.message`, `cc.battery*` and `cc.max_height`. The view owns the
-- edit draft (`cc.order`, `cc.edited`): the host stores a draft that differs from what is saved.
-- Host lists are lists of tables, so an order is stored as {{id=...},...}; here it is a plain id list.
local function ids(list) local out={} for i,item in ipairs(list) do out[i]=item.id end return out end
local function split(joined) local out={} for id in string.gmatch(joined,"[^,]+") do table.insert(out,id) end return out end
local function index(list,id) for i,v in ipairs(list) do if v==id then return i end end return nil end
local function store(order) local out={} for i,id in ipairs(order) do out[i]={id=id} end return out end
local function edit(s,order) s["cc.order"]=store(order) s["cc.edited"]=true end
-- The Calendar page's month (the popout's, `popouts/behavior.luau`): the host gives today and the first month; only the browsed month is here.
local months={"bead.common.month-january","bead.common.month-february","bead.common.month-march","bead.common.month-april","bead.common.month-may","bead.common.month-june","bead.common.month-july","bead.common.month-august","bead.common.month-september","bead.common.month-october","bead.common.month-november","bead.common.month-december"}
local weekdays={"bead.common.weekday-short-sun","bead.common.weekday-short-mon","bead.common.weekday-short-tue","bead.common.weekday-short-wed","bead.common.weekday-short-thu","bead.common.weekday-short-fri","bead.common.weekday-short-sat"}
local longWeekdays={"bead.common.weekday-long-sunday","bead.common.weekday-long-monday","bead.common.weekday-long-tuesday","bead.common.weekday-long-wednesday","bead.common.weekday-long-thursday","bead.common.weekday-long-friday","bead.common.weekday-long-saturday"}
local function weekdayOf(y,m,d)
    local adjusted=m<3 and y-1 or y
    local offsets={0,3,2,5,0,3,5,1,4,6,2,4}
    return (adjusted+math.floor(adjusted/4)-math.floor(adjusted/100)+math.floor(adjusted/400)+offsets[m]+d)%7
end
-- "Friday, 15 January" for a stored "2027-01-15".
local function dayName(key)
    local y,m,d=string.match(key,"^(%d%d%d%d)%-(%d%d)%-(%d%d)$")
    if not y then return "" end
    y,m,d=tonumber(y),tonumber(m),tonumber(d)
    if not months[m] then return "" end
    return tr("bead.dashboard.date-line",{weekday=tr(longWeekdays[weekdayOf(y,m,d)+1]),day=d,month=tr(months[m])})
end
-- The Calendar page's event fields: `cc.event_id` is empty for a new event.
local function clearEvent(s) s["cc.event_title"]="" s["cc.event_time"]="" s["cc.event_id"]="" end
local function daysInMonth(year,month)
    if month==2 then return year%4==0 and (year%100~=0 or year%400==0) and 29 or 28 end
    return ({31,28,31,30,31,30,31,31,30,31,30,31})[month]
end
local function valid(year,month)
    return year%1==0 and month%1==0 and year>=1 and year<=9999 and month>=1 and month<=12
end
local function shifted(y,m,delta)
    m+=delta
    y+=math.floor((m-1)/12)
    return y,(m-1)%12+1
end
local behavior={stores={
    ["view.detached"]=false,["panel.open"]=true,["view.edge"]="right",
    -- A status page is always inside `scroll`, so a Wi-Fi form field is `<prefix>status-popout.<field>`.
    ["cc.detail_focus_prefix"]="control-center.scroll.detail.",["view.form"]="docked",["view.detachable"]=false,
    ["cc.page"]="home",["cc.detail"]="",["cc.scroll"]=0,["cc.max_height"]=800,["cc.flip"]=0,["cc.sheet"]=false,
    -- The Session page's menu (the host's session-menu handler fills these in).
    ["session.enabled"]=false,["session.busy"]=false,["session.confirm"]="",["session.confirm_action"]="",["session.message"]="",
    ["cc.src"]={},["cc.views"]={},["cc.saved"]={},["cc.saved_known"]=false,["cc.writable"]=false,["cc.message"]="",
    ["cc.battery"]="",["cc.battery_icon"]="battery_charging_full",["cc.battery_estimate"]="",
    ["cc.notice_note"]="",["cc.notices"]={},["cc.updates"]=0,["cc.updates_summary"]="",["cc.updates_detail"]="",["cc.updates_checked"]="",["cc.updates_health"]="",
    ["cc.updates_packages"]={},["cc.updates_can_refresh"]=false,["cc.updates_can_open"]=false,["cc.updates_scroll"]=0,["cc.notice_count"]=0,["cc.notice_ready"]=false,["cc.notice_clear"]=false,
    ["cc.vpn"]={},["cc.vpn_message"]="",
    ["cc.edited"]=false,["cc.order"]={},["cc.drag"]="",
    ["cc.agenda"]={},["cc.agenda_note"]="",["cc.agenda_scroll"]=0,["cc.agenda_writable"]=false,
    ["cc.event_day"]="",["cc.event_title"]="",["cc.event_time"]="",["cc.event_id"]="",
    -- NCV2, the Settings tab: the host's rows (the index of pages, or what the query finds) and the view's query.
    ["cc.settings_rows"]={},["cc.settings_ready"]=false,["cc.settings_query"]="",["cc.settings_scroll"]=0,
    ["calendar.ready"]=false,["calendar.initialized"]=false,["calendar.follow_today"]=false,["calendar.year"]=1970,["calendar.month"]=1,
    ["calendar.first_weekday"]=1,["calendar.today"]="",
},actions={
    calendar_month=function(s,delta)
        if type(delta)~="number" or delta%1~=0 or math.abs(delta)>1200 then return end
        local y,m=shifted(s["calendar.year"],s["calendar.month"],delta)
        if valid(y,m) then
            s["calendar.follow_today"]=false
            s["calendar.year"],s["calendar.month"]=y,m
        end
    end,
    -- A day of the month: its events and the fields to add one. The same day again goes back to what comes next.
    calendar_pick=function(s,day)
        s["cc.event_day"]=s["cc.event_day"]~=day and day or ""
        s["cc.agenda_scroll"]=0
        clearEvent(s)
    end,
    -- An event added in Nacre goes into the fields; the host adds, changes and deletes (`cc.do`).
    calendar_edit=function(s,id)
        for _,row in ipairs(s["cc.agenda"]) do
            if row.id==id and row.own~="" then
                if s["cc.event_id"]==row.own then clearEvent(s) return end
                s["cc.event_day"],s["cc.event_id"],s["cc.event_title"],s["cc.event_time"]=row.day,row.own,row.title,row.clock
                return
            end
        end
    end,
    close=function(s) s["panel.open"]=false s["network.secret"]="" s["bluetooth.secret"]="" end,
    -- The control-center runtime authorizes and handles this host action (verb:source[:argument]).
    ["cc.do"]=function(_) end,
    -- The window header's Dock button and the docked Detach button (ui/components/window-header.luau); the host moves the app.
    ["view.dock"]=function(_) end,
    ["view.detach"]=function(_) end,
    -- Every page change alternates `cc.flip`, which the view turns into the 220 ms slide (also set by the host).
    page=function(s,name)
        s["network.secret"]="" s["bluetooth.secret"]="" s["cc.page"]=name s["cc.drag"]="" s["cc.scroll"]=0 s["cc.flip"]=1-s["cc.flip"]
        s["cc.settings_query"]="" s["cc.settings_scroll"]=0 s["cc.event_day"]="" clearEvent(s)
    end,
    detail=function(s,id) s["cc.page"]="detail" s["cc.detail"]=id s["cc.scroll"]=0 s["cc.flip"]=1-s["cc.flip"] end,
    ["session.select"]=function(_) end,["session.confirm"]=function(_) end,["session.cancel"]=function(_) end,
    -- Entering the editor copies the shown order into the draft; nothing is saved until a change.
    begin=function(s,joined)
        if not s["cc.edited"] then s["cc.order"]=store(split(joined)) end
        s["cc.page"]="edit" s["cc.drag"]="" s["cc.scroll"]=0
    end,
    -- A press starts a drag on that tile; moving over another tile moves the dragged one to its place.
    touch=function(s,id)
        if not s["bead.pressed"] or s["cc.drag"]=="" then s["cc.drag"]=id return end
        local order=ids(s["cc.order"])
        local from,to=index(order,s["cc.drag"]),index(order,id)
        if from and to and from~=to then
            table.remove(order,from)
            table.insert(order,to,s["cc.drag"])
            edit(s,order)
        end
    end,
    remove=function(s,id)
        local order=ids(s["cc.order"])
        local at=index(order,id)
        if at then table.remove(order,at) edit(s,order) end
    end,
    add=function(s,id)
        local order=ids(s["cc.order"])
        if not index(order,id) then table.insert(order,id) edit(s,order) end
        s["cc.page"]="edit"
    end,
    reset=function(s,joined) edit(s,split(joined)) end,
},computed={
    ["calendar.title"]=function(s)
        return tr("bead.common.month-year",{month=tr(months[s["calendar.month"]]),year=s["calendar.year"]})
    end,
    ["calendar.weekdays"]=function(s)
        local out={}
        for i=0,6 do
            local day=(s["calendar.first_weekday"]+i)%7
            out[i+1]={id="weekday-"..day,name=tr(weekdays[day+1])}
        end
        return out
    end,
    ["calendar.days"]=function(s)
        local y,m,first=s["calendar.year"],s["calendar.month"],s["calendar.first_weekday"]
        local leading=(weekdayOf(y,m,1)-first)%7
        local marked={}
        for _,row in ipairs(s["cc.agenda"]) do if row.day then marked[row.day]=true end end
        local out={}
        for i=0,41 do
            local day=i-leading+1
            local year,month=y,m
            if day<1 then
                year,month=shifted(y,m,-1)
                day+=daysInMonth(year,month)
            elseif day>daysInMonth(y,m) then
                day-=daysInMonth(y,m)
                year,month=shifted(y,m,1)
            end
            local key=string.format("%04d-%02d-%02d",year,month,day)
            local inRange=year>=1 and year<=9999
            out[i+1]={id=key,label=inRange and tostring(day) or "",in_month=year==y and month==m,
                today=inRange and key==s["calendar.today"],selected=key==s["cc.event_day"],marked=marked[key]==true,name=dayName(key)}
        end
        return out
    end,
    -- The chosen day's events, or the next few.
    ["cc.agenda_shown"]=function(s)
        local day,out=s["cc.event_day"],{}
        for _,row in ipairs(s["cc.agenda"]) do
            if day=="" and #out<8 or day~="" and row.day==day then out[#out+1]=row end
        end
        return out
    end,
    ["cc.event_day_name"]=function(s) return dayName(s["cc.event_day"]) end,
}}

-- Bindings used by the shared detail builders; service flows live in the adapters.
for key,value in pairs({
    ["view.width"]=0,["view.height"]=0,
    ["network.health_message"]="",["network.secret"]="",["network.hidden_ssid"]="",["network.hidden_security"]="wpa_psk",["network.reveal"]=false,
    ["bluetooth.secret"]="",["bluetooth.reveal"]=false,["battery.level"]=0,
    ["status.primary"]="",["status.secondary"]="",["status.detail"]="",["cc.audio_devices"]={},["cc.streams"]={},
    ["audio.peak"]=0,["audio.peak_on"]=false,
    -- The docked pages' own projections (`Status::project`), declared here rather than by whichever page's builder ran.
    ["status.ready"]=false,["status.active"]=false,["status.heading"]="",["status.icon"]="",["status.kind"]="",["status.health"]="",
    ["status.device"]="",["status.mute"]="",["audio.input_device"]="",["audio.level"]=0,["audio.level_available"]=false,
    ["status.peek.title"]="",["status.peek.summary"]="",["status.peek.detail"]="",["status.peek.devices"]={},
    ["network.scan_enabled"]=false,["network.scanning"]=false,["network.scan_label"]="",
    ["network.wifi_checked"]=false,["network.wifi_message"]="",["network.rows"]={},["network.saved"]={},["network.view"]="list",
    ["network.link_visible"]=false,["network.link_message"]="",["network.prompt_label"]="",["network.form_error"]="",
    ["network.form_busy"]=false,["network.can_hidden"]=false,["network.can_forget"]=false,
    ["bluetooth.power_visible"]=false,["bluetooth.devices"]={},["bluetooth.list_message"]="",["bluetooth.empty_text"]="",
    ["bluetooth.scan_label"]="",["bluetooth.scan_enabled"]=false,["bluetooth.scanning"]=false,["bluetooth.view"]="list",
    ["bluetooth.pair_title"]="",["bluetooth.pair_kind"]="waiting",["bluetooth.pair_text"]="",["bluetooth.pair_countdown"]="",
    ["bluetooth.pair_error"]="",["bluetooth.pair_busy"]=false,["bluetooth.pair_retry"]=false,
}) do behavior.stores[key]=value end
for _,name in ipairs({"network.scan","network.connect","network.disconnect","network.open","network.cancel",
    "network.join","network.forget_ask","network.forget","bluetooth.pair","bluetooth.scan",
    "bluetooth.link","bluetooth.pair_respond","bluetooth.pair_cancel","bluetooth.pair_retry"}) do
    behavior.actions[name]=function(_) end
end
behavior.actions["network.toggle_reveal"]=function(s) s["network.reveal"]=not s["network.reveal"] end
behavior.actions["bluetooth.toggle_reveal"]=function(s) s["bluetooth.reveal"]=not s["bluetooth.reveal"] end
behavior.actions["network.set_security"]=function(s,id)
    if id=="open" or id=="wpa_psk" or id=="sae" then s["network.hidden_security"]=id end
end
return behavior
