-- SPDX-License-Identifier: GPL-3.0-only
-- Stores below are projected by `chat.rs`; the view only reads them.
return {stores={
    ["panel.open"]=true,["panel.hover_opened"]=false,["panel.anchor_hovered"]=false,["view.detached"]=false,["view.edge"]="left",
    -- Form, given size (0: docked at the spec size) and scroll stage (ui/components/panel.luau).
    ["view.form"]="docked",["view.width"]=0,["view.height"]=0,["view.stage.x"]=0,["view.stage.y"]=0,["view.detachable"]=false,
    -- False through the sidebar's slides and while it is parked (reload.rs): the running dots pulse only when true.
    ["panel.settled"]=true,
    ["chat.labels"]={},["chat.section"]="launcher",["chat.pinned"]=false,["chat.height"]=0,["chat.edge"]=0,["chat.button"]=0,["chat.inner"]=0,
    ["chat.draft"]="",["chat.placeholder"]="",
    ["chat.scroll"]=0,["chat.extent"]=0,["chat.cells"]={},["chat.empty"]=true,
    ["chat.transcript_top"]=0,["chat.transcript_height"]=0,
    ["chat.title"]="",["chat.subtitle"]="",["chat.menu.open"]=false,["chat.status"]="",["chat.status_error"]=false,["chat.status_top"]=0,["chat.status_height"]=0,
    ["chat.has_question"]=false,["chat.question_rows"]={},["chat.question_top"]=0,["chat.question_height"]=0,
    ["chat.question_extent"]=0,["chat.qscroll"]=0,
    ["chat.answer.0"]="",["chat.answer.1"]="",["chat.answer.2"]="",["chat.answer.3"]="",
    ["chat.composer_top"]=0,["chat.composer_height"]=0,
    ["chat.busy"]=false,["chat.workspace"]=false,["chat.missing"]=false,["chat.brain"]=true,["chat.can_new"]=false,["chat.can_workspace"]=false,
    ["chat.can_send"]=false,["chat.can_reply"]=false,["chat.can_stop"]=false,
    ["chat.provider"]="",
    ["launcher.chats"]={},["launcher.provider"]="",
    ["launcher.search"]="",["launcher.selected"]="",["launcher.warning"]="",["launcher.empty_state"]="",
    ["launcher.quick_chat"]=false,["launcher.can_new"]=false,["launcher.can_open"]=false,["launcher.scroll"]=0,
},actions={
    close=function(s) s["panel.open"]=false s["chat.pinned"]=false s["panel.anchor_hovered"]=false end,
    -- The chat Runtime authorizes and handles this host action.
    ["chat.do"]=function(_) end,
    -- The window header's Dock button and the docked Detach button (ui/components/window-header.luau); the host moves the app.
    ["view.dock"]=function(_) end,
    ["view.detach"]=function(_) end,
    ["chat.menu.toggle"]=function(s) s["chat.menu.open"]=not s["chat.menu.open"] end,
    ["chat.menu.close"]=function(s) s["chat.menu.open"]=false end,
},computed={
    ["panel.close_on_leave"]=function(s) return s["panel.hover_opened"] and not s["chat.pinned"] and not s["view.detached"] end,
}}
