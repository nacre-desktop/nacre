-- SPDX-License-Identifier: GPL-3.0-only
local function body_height(s)
  return s["extras.body_height"] or 424
end

local function wallpaper_item_matches(item,s)
  local query=tostring(s["extras.query"] or "")
  -- No words match every row: build nothing (this runs for every row, several times a move).
  if not query:find("%S") then return true end
  local text=(tostring(item.title or "").." "..tostring(item.id or "")):lower()
  -- "video" and "still" also match the media type (a still is an image that is not animated).
  local media=item.kind=="video" and "video" or (item.animated~=true and "still" or "")
  for word in query:lower():gmatch("%S+") do
    if not text:find(word,1,true) and word~=media then return false end
  end
  return true
end

local function normalized_selection(s)
  if s["extras.kind"] == "wallpaper" then
    local selected_id=s["extras.wallpaper.selection_id"] or ""
    local visible=0
    for _,item in ipairs(s["extras.rows"] or {}) do
      if wallpaper_item_matches(item,s) then
        visible=visible+1
        if selected_id~="" and item.id==selected_id then return visible end
      end
    end
    visible=0
    for _,item in ipairs(s["extras.rows"] or {}) do
      if wallpaper_item_matches(item,s) then
        visible=visible+1
        if item.active==true then return visible end
      end
    end
    return math.max(1,math.min(s["extras.selection"] or 1,visible))
  end
  if s["extras.selection_query"] ~= (s["extras.query"] or "") then
    return 1
  end
  return math.max(1,s["extras.selection"] or 1)
end

local function unwrapped_selection(s, target, count, current)
  if count == 0 then return target end
  local position=s["extras.wallpaper.position"] or current
  local represented=((math.floor(position-1)%count)+1)
  if represented~=current then position=current end
  local delta=target-current
  if delta>count/2 then delta-=count elseif delta< -count/2 then delta+=count end
  return position+delta
end

local function includes(kind, query, item, s)
  if kind == "overview" then
    return ((tostring(item.title or "").." "..tostring(item.app_id or "")):lower()):find(query,1,true) ~= nil
  elseif kind == "keybindings" then
    -- The shown label and the topic's key: "enter" and "return" both find a Return bind.
    return ((tostring(item.key or "").." "..tostring(item.raw_key or "").." "..tostring(item.description or "")):lower()):find(query,1,true) ~= nil
  elseif kind == "wallpaper" then
    return wallpaper_item_matches(item,s)
  end
  return true
end

local function source_rows(s)
  local kind = s["extras.kind"]
  return kind, tostring(s["extras.query"] or ""):lower(),
    kind == "overview" and (s["extras.windows"] or {}) or (s["extras.rows"] or {})
end

-- `selection`: normalized_selection(s), when the caller has it already.
-- Strand rows carry no `selected`: its view finds the selected pearl, so a step does not re-run this copy of every row.
local function filtered(s, selection)
  local kind, query, source = source_rows(s)
  local out = {}
  local strand = kind == "wallpaper"
  if not strand then selection = selection or normalized_selection(s) end
  for _, source_item in ipairs(source) do
    -- Palette rows arrive already filtered and ordered by menu.query. Luau must not
    -- change the engine's query semantics, ranking, or result order.
    if includes(kind, query, source_item, s) then
      local item = {}; for k, v in pairs(source_item) do item[k] = v end
      item.selection_index = #out+1
      if not strand then item.selected = kind ~= "keybindings" and item.selection_index == selection end
      out[#out+1] = item
    end
  end
  return out
end

-- True as soon as one row matches; avoids copying every row just to count them.
local function any_match(s)
  local kind, query, source = source_rows(s)
  for _, item in ipairs(source) do
    if includes(kind, query, item, s) then return true end
  end
  return false
end

local function groups(s)
  -- Only the overview renders workspace groups; skip the full filtered() pass elsewhere.
  if s["extras.available"] == false or s["extras.kind"] ~= "overview" then return {} end
  local visible, by_id, result, workspaces = filtered(s), {}, {}, {}
  for _, ws in ipairs(s["extras.workspaces"] or {}) do
    local entry = { id = ws.id, index = ws.index, name = ws.name or "", output = ws.output,
      workspace = ws, windows = {} }
    by_id[ws.id] = entry
    workspaces[#workspaces+1] = entry
  end
  if s["extras.per_output"] ~= true then
    local present = {}
    for _, ws in ipairs(workspaces) do present[ws.index] = true end
    local limit = math.max(0,math.floor(s["extras.workspace_count"] or 7))
    for index=1,limit do
      if not present[index] then
        local id = "__default:"..tostring(index)
        local entry = { id=id, index=index, name="", workspace={id=id,index=index,name=""}, windows={} }
        by_id[id] = entry
        workspaces[#workspaces+1] = entry
      end
    end
  end
  for _, window in ipairs(visible) do
    local group = by_id[window.workspace]
    if group then group.windows[#group.windows+1] = window end
  end
  table.sort(workspaces,function(a,b)
    if a.index ~= b.index then return (a.index or 0)<(b.index or 0) end
    return tostring(a.id)<tostring(b.id)
  end)
  for _, ws in ipairs(workspaces) do
    local group = by_id[ws.id]
    if group and (s["extras.per_output"] == true or (ws.index > 0 and
      (ws.index <= (s["extras.workspace_count"] or 7) or #group.windows > 0))) then result[#result+1] = group end
  end
  return result
end

local function step(s, delta)
  local kind = s["extras.kind"]
  local query = s["extras.query"] or ""
  if s["extras.selection_query"] ~= query then
    s["extras.selection"] = kind == "wallpaper" and normalized_selection(s) or 1
    s["extras.selection_query"] = query
    s["extras.scroll"] = 0
  end
  if kind == "keybindings" then
    local rows = filtered(s)
    local step_size = s["extras.scroll_step"] or 47
    local extent = math.max(0,#rows*step_size-(s["extras.shortcuts_row_gap"] or 5))
    local maximum = math.max(0,extent-body_height(s))
    s["extras.scroll"] = math.clamp((s["extras.scroll"] or 0)+delta*step_size,0,maximum)
    return
  end
  local current=normalized_selection(s)
  local rows=filtered(s,current)
  local count = #rows
  local index = count == 0 and 1 or (kind == "wallpaper" and ((current-1+delta)%count)+1 or math.clamp(current+delta,1,count))
  if kind=="wallpaper" then s["extras.wallpaper.position"]=unwrapped_selection(s,index,count,current) end
  s["extras.selection"] = index
  if kind == "wallpaper" then
    local item=rows[index]
    s["extras.wallpaper.selection_id"]=item and item.id or ""
    if item then s["extras.request"]="wallpaper:move:"..tostring(item.id) end
  end
  if kind == "palette" and count > 0 then
    local pitch = s["extras.palette_row_pitch"] or 64
    local top = (index-1)*pitch
    local bottom = top+(s["extras.palette_row_height"] or 58)
    local scroll = s["extras.scroll"] or 0
    if top < scroll then scroll = top elseif bottom > scroll+body_height(s) then scroll = bottom-body_height(s) end
    s["extras.scroll"] = math.max(0,scroll)
  end
end

local function choose(s)
  local kind = s["extras.kind"]
  if kind == "keybindings" then return end
  local query = s["extras.query"] or ""
  if s["extras.selection_query"] ~= query then
    s["extras.selection"] = kind == "wallpaper" and normalized_selection(s) or 1
    s["extras.selection_query"] = query
  end
  local selection=normalized_selection(s)
  local item = filtered(s,selection)[selection]
  if not item or item.disabled == true then return end
  if kind == "wallpaper" then s["extras.wallpaper.selection_id"]=item.id end
  if kind == "overview" then s["extras.request"] = "focus:"..tostring(item.id)
  elseif kind == "wallpaper" then s["extras.request"] = "wallpaper:commit:"..tostring(item.id)
  elseif kind == "palette" then s["extras.request"] = "activate:"..tostring(item.id) end
end

local exports = {
  stores = {
    ["panel.open"] = false, ["extras.kind"] = "overview", ["extras.windows"] = {},
    -- Form, given size (0: docked at the spec size) and scroll stage (ui/components/panel.luau).
    ["view.form"] = "docked", ["view.width"] = 0, ["view.height"] = 0, ["view.stage.x"] = 0, ["view.stage.y"] = 0,
    ["extras.workspaces"] = {}, ["extras.rows"] = {}, ["extras.available"] = true,
    ["extras.per_output"] = false, ["extras.workspace_count"] = 7,
    ["extras.message"] = "", ["extras.query"] = "", ["extras.scroll"] = 0,
    ["extras.wallpaper.revision"] = 0,
    ["extras.wallpaper.resource_revision"] = 0,
    ["extras.wallpaper.loading"] = false, ["extras.wallpaper.folder"] = "~/Pictures/Wallpapers",
    ["extras.wallpaper.can_pause"] = false, ["extras.wallpaper.paused"] = false,
    ["extras.wallpaper.selection_id"] = "",
    ["extras.wallpaper.position"] = 1, ["extras.wallpaper.glide"] = false, ["extras.wallpaper.entry_ms"] = -1, ["extras.wallpaper.visit"] = 0, ["extras.wallpaper.ground_clash"] = false,
    ["extras.wallpaper.resolution"] = "", ["extras.wallpaper.resolution_id"] = "",
    ["extras.viewport.width"] = 1440, ["extras.viewport.height"] = 900,
    ["extras.body_height"] = 424, ["extras.palette_row_pitch"] = 64,
    ["extras.palette_row_height"] = 58, ["extras.scroll_step"] = 47,
    ["extras.shortcuts_row_gap"] = 5,
    ["extras.selection"] = 1, ["extras.selection_query"] = "", ["extras.request"] = "",
    ["extras.do"] = "",
  },
  computed = {
    -- Strand draws its own full-screen composition: no joined frame art (it took a veil band for the panel body).
    ["view.frame"] = function(s) return s["extras.kind"] ~= "wallpaper" end,
    ["extras.filtered"] = filtered,
    ["extras.groups"] = groups,
    ["extras.empty"] = function(s)
      return s["extras.kind"] == "keybindings" and s["extras.available"] ~= false and not any_match(s)
    end,
    ["extras.empty_message"] = function(s)
      if s["extras.available"] == false then
        if s["extras.message"] ~= "" then return s["extras.message"] end
        return tr("bead.extras.unavailable")
      end
      if s["extras.kind"] == "wallpaper" then
        if s["extras.wallpaper.loading"] == true then return tr("bead.extras.wallpapers-loading") end
        if not any_match(s) then return #(s["extras.rows"] or {}) == 0 and tr("bead.dashboard.wallpaper-empty", {folder = s["extras.wallpaper.folder"]}) or tr("bead.extras.no-wallpapers") end
      end
      if s["extras.kind"] == "keybindings" then return tr("bead.extras.no-shortcuts") end
      return tr("bead.extras.no-items")
    end,
    ["extras.status_message"] = function(s)
      if s["extras.message"] ~= "" then return s["extras.message"] end
      if s["extras.available"] == false then return tr("bead.extras.unavailable") end
      return ""
    end,
    ["extras.status_visible"] = function(s)
      return s["extras.message"] ~= "" or s["extras.available"] == false
    end,
    ["extras.title"] = function(s)
      local titles = {overview="bead.extras.title-windows", palette="bead.extras.title-commands", keybindings="bead.extras.title-shortcuts", wallpaper="bead.extras.title-wallpapers"}
      return tr(titles[s["extras.kind"]] or "bead.extras.title-default")
    end,
    ["extras.placeholder"] = function(s)
      local holders = {overview="bead.extras.search-windows", palette="bead.extras.search-commands", keybindings="bead.extras.search-shortcuts", wallpaper="bead.extras.search-wallpapers"}
      return tr(holders[s["extras.kind"]] or "bead.extras.search-default")
    end,
  },
  actions = {
    ["extras.next"] = function(s) step(s,1) end,
    ["extras.prev"] = function(s) step(s,-1) end,
    -- Wheel or trackpad flick (Bead's scroll_steps already limits it to one step per 60 ms): the same move, but the
    -- last pearl lands 240 ms after the last event (the prototype's sdWheel), not 100 ms.
    ["strand_wheel"] = function(s,delta)
      step(s,delta)
      local request=s["extras.request"]
      if type(request)=="string" then s["extras.request"]=request:gsub("^wallpaper:move:","wallpaper:wheel:") end
    end,
    ["extras.choose"] = choose,
    ["extras.shuffle"] = function(s)
      local count=#filtered(s)
      if count>1 then step(s,math.random(1,count-1)) end
    end,
    ["extras.close"] = function(s) s["panel.open"] = false end,
    ["close"] = function(s) s["panel.open"] = false end,
    ["extras.select"] = function(s, id)
      local query = s["extras.query"] or ""
      local previous=normalized_selection(s)
      s["extras.selection_query"] = query
      if s["extras.kind"] == "wallpaper" then s["extras.wallpaper.selection_id"] = id end
      local rows=filtered(s)
      for index, item in ipairs(rows) do
        if item.id == id then
          s["extras.selection"] = index
          if s["extras.kind"]=="wallpaper" then
            s["extras.wallpaper.position"]=unwrapped_selection(s,index,#rows,previous)
          end
          return
        end
      end
    end,
    -- Runtime intercepts this registered daemon action argument and calls Extras::act.
    ["extras.do"] = function(_) end,
  },
}

-- Workspace-local scroll offsets are bounded and die with the open panel.
for index=1,64 do exports.stores["extras.window_scroll."..index]=0 end
return exports
