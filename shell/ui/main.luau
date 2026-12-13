-- SPDX-License-Identifier: GPL-3.0-only
local ui = require("bead.ui")
local kit = require("bead.kit")
local Sidebar = require("./components/sidebar")
local AppGrid = require("./components/app-grid")
local Results = require("./components/results")
local Quick = require("./components/quick")
local Form = require("./components/form")
local Plugins = require("./components/plugins")
local M = require("./components/metrics")
local Panel = require("./components/panel")
local Header = require("./components/window-header")
local plugin_active=ui.resolve_for_check(ui.bind("launcher.plugin.active"))
local show_quick=not plugin_active and M.show(ui.resolve_for_check(ui.bind("bead.viewport.width")),ui.resolve_for_check(ui.bind("launcher.quick_allowed")))
-- Docked, the Detach button ends the search row, beside the field.
local detach=Header.Detach()
local DETACH_ROOM=detach and Header.height+8 or 0
-- Prefix chips follow the same optional-component capabilities as menu rows.
local function HintRow()
    local hints={"> "..ui.tr("bead.launcher.hint-actions"),"= "..ui.tr("bead.launcher.hint-calculate"),": "..ui.tr("bead.launcher.hint-files")}
    if ui.resolve_for_check(ui.bind("launcher.hint_brain")) then
        table.insert(hints,3,"# "..ui.tr("bead.launcher.hint-brain"))
    end
    if ui.resolve_for_check(ui.bind("launcher.hint_ai")) then
        table.insert(hints,"? "..ui.tr("bead.launcher.hint-ai"))
    end
    local chips={}
    for index,label in ipairs(hints) do
        chips[index]=ui.Box{id="hint"..index,width=math.floor(#label*6.1+14),height=24,radius=6,border_width=1,border_color=ui.alpha("onSurface",.12),
            ui.Text{position="absolute",left=0,top=3,width=math.floor(#label*6.1+14),height=18,text=label,font_size=11.333,text_align="center",color="onSurfaceVariant"}}
    end
    -- Inside the search field, from the bottom so they follow a window's height (31 = 590 - 535 - 24 when docked).
    return ui.Row{id="hints",position="absolute",right=34+DETACH_ROOM,bottom=31,height=24,gap=6,visible=ui.bind("launcher.hints"),table.unpack(chips)}
end
local function Chooser()
    local id=ui.resolve_for_check(ui.bind("launcher.chooser"))
    if id=="" then return ui.Box{visible=false,width=0,height=0} end
    local group
    for _,item in ipairs(ui.resolve_for_check(ui.bind("launcher.apps"))) do
        if item.id==id then group=item break end
    end
    if not group then return ui.Box{visible=false,width=0,height=0} end
    local options={}
    for _,choice in ipairs(group.choices or {}) do
        options[#options+1]=kit.Button{id="choice-"..choice.id,width="fill",height=36,padding=6,radius=7,
            fill=choice.checked and ui.tint("surfaceContainer","primaryVivid",.13) or "transparent",
            aria_label=choice.name,selected=choice.checked,on_activate=ui.action("select_app",choice.id),
            ui.Row{width="fill",height=36,align="center",gap=8,
                ui.Text{text=choice.checked and "check" or "",width=18,height=20,family="Material Symbols Rounded",font_size=16,color="primaryVivid"},
                ui.Text{text=choice.name,grow=1,height=22,font_size=13.333,color="onSurface"}}
        }
    end
    return kit.Card{id="value-chooser",position="absolute",right=8,top=2,width=300,gap=4,padding=8,
        radius=10,fill="surfaceContainerHigh",border_width=1,border_color="outlineVariant",
        ui.Text{id="chooser-title",text=group.name,height=24,font_size=13.333,color="onSurfaceVariant"},
        table.unpack(options)}
end
local has_detail = ui.resolve_for_check(ui.bind("launcher.has_detail"))
local detail_only = has_detail and ui.resolve_for_check(ui.bind("launcher.result_count")) == 0
local detail = ui.Box{visible=false,height=0}
if has_detail then
    local value=ui.resolve_for_check(ui.bind("launcher.conversion.value"))
    local description=ui.resolve_for_check(ui.bind("launcher.conversion.description"))
    local error=ui.resolve_for_check(ui.bind("launcher.conversion.error"))
    local message=ui.resolve_for_check(ui.bind("launcher.message"))
    detail=ui.Column{id="engine-detail",gap=6,padding_top=12,padding_bottom=12,
        ui.Text{id="conversion-value",text=value,visible=value~="",font_size=24,height=72},
        ui.Text{text=description,visible=description~="",font_size=13.333,height=20,color="onSurfaceVariant"},
        ui.Text{text=error,visible=error~="",font_size=13.333,height=40,color="error"},
        ui.Text{id="engine-guidance",text=message,visible=message~="" and ui.resolve_for_check(ui.bind("launcher.result_count"))==0,font_size=13.333,height=40,color="onSurfaceVariant"},
    }
end
-- The floating card's chrome is never a window's.
local card=ui.resolve_for_check(ui.bind("view.detached"))==true and ui.resolve_for_check(ui.bind("view.form"))~="window"
-- A window fills its given size down to the minimum; the 474 px quick card needs the docked height under its header.
local given_w,given_h=Panel.given("width"),Panel.given("height")
local window=M.window()
local panel={edge="bottom",id="launcher",width=given_w and M.width(given_w) or 1100,height=given_h and math.max(given_h,show_quick and 590+(window and M.window_header or 0) or M.min_height) or 590,
    max_width=not given_w and "90%" or nil,max_height=not given_h and "90%" or nil,
    open=ui.bind("panel.open"),fade=false,reveal=true,
    -- Lacquer (locked 2026-11-17): the floating card has a 1 px rim, a lit top edge and a short contact shadow; the drawer stays flush.
    radius=12,fill="surface",border_width=card and 1 or nil,border_color=card and ui.alpha("onSurface",.05) or nil,shadow=card and {blur=4,spread=0,dy=1,alpha=.6} or nil,
    padding_left=12,padding_right=20,padding_top=16,padding_bottom=18,gap=15}
-- An inline form (reminder, TUI/web app, imports, recording sound, confirmations) covers the whole launcher, as in QML.
if ui.resolve_for_check(ui.bind("launcher.form.kind"))~="" then
    panel.padding_left,panel.padding_right,panel.padding_top,panel.padding_bottom=0,0,0,0
    panel[1]=Form{}
    return Panel.Panel(panel)
end
local content={
    ui.Text{text=ui.bind("launcher.route_title"),font_size=16,font_weight=600,height=32},
    ui.Text{text=ui.bind("launcher.subtitle"),color="onSurfaceVariant",font_size=13.333,height=20},
    ui.Text{id="source-error",text=ui.bind("launcher.error"),visible=ui.bind("launcher.failed"),color="error",font_size=13.333,height=20},
    detail,
    ui.Text{id="no-results",text=ui.bind("launcher.empty_text"),visible=not plugin_active and ui.bind("launcher.empty"),color="onSurfaceVariant",font_size=13.333,height=20},
    ui.resolve_for_check(ui.bind("launcher.plugin.active")) and Plugins()
        or detail_only and ui.Box{grow=1} or ui.resolve_for_check(ui.bind("launcher.grid"))
        and ui.Box{id="grid-host",grow=1,AppGrid{}}
        or ui.Box{id="results-host",grow=1,Results{},Chooser()},
    ui.Box{height=10},
}
-- D11: no section title that repeats the page title ("Applications" twice).
if ui.resolve_for_check(ui.bind("launcher.subtitle"))==ui.resolve_for_check(ui.bind("launcher.route_title")) then
    table.remove(content,2)
end
local body={
    ui.Row{grow=1,
        ui.memo("launcher.sidebar",{},function() return Sidebar{} end),
        ui.Box{width=18,height="fill",
            ui.Box{position="absolute",left=8,top=2,width=1,height="98%",fill="outlineVariant"},
        },
        ui.Column{grow=1,gap=8,table.unpack(content)},
        show_quick and ui.Box{width=M.quick_width+M.quick_gap,height=0,shrink=0} or nil,
    },
    -- The form is an input: a window's card sits under its header.
    show_quick and ui.memo("launcher.quick",{window=window},function() return Quick{} end) or ui.Box{id="quick",position="absolute",visible=false,width=0,height=0},
    -- An anonymous row: the field keeps its `launcher.search` id.
    ui.Row{width="fill",height=49,shrink=0,gap=8,align="center",
        kit.TextInput{id="search",text=ui.bind("launcher.search.text"),placeholder=ui.tr("bead.launcher.search-placeholder"),
            height=49,padding=15,radius=12,font_size=16,width=0,grow=1,fill=ui.tint("surface","onSurface",.07),border_width=1.5,border_color=ui.alpha("primaryVivid",.55)},
        detach},
    ui.memo("launcher.hints",{},HintRow),
}
if window then table.insert(body,1,Header.Header{width="fill",title=ui.tr("bead.launcher.window-title"),edge="bottom"}) end
for index,child in ipairs(body) do panel[index]=child end
if card then panel[#panel+1]=ui.Box{id="lit-edge",position="absolute",left=7,right=7,top=0,height=1,fill=ui.alpha("surfaceBright",.6)} end
return Panel.Panel(panel)
