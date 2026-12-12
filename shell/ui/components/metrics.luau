-- SPDX-License-Identifier: GPL-3.0-only
-- QML launcher detail geometry, expressed with the shared theme scale.
local T=require("bead.kit").tokens
local ui=require("bead.ui")
local Panel=require("./panel")
local S=T.spacing
local M={}
function M.hovered(id)
    local key=id:gsub(".",function(c) return string.format("%02x",string.byte(c)) end)
    return string.find(ui.resolve_for_check(ui.bind("bead.hovered")),".k"..key..".",1,true)~=nil
end
-- Keep launcher image sizes in UI settings; the shell prewarmer reads the
-- matching offscreen warm scene rather than duplicating layout constants.
M.grid_icon=36
M.result_icon=30
M.result_title_font=(T.text.body-1)*4/3
M.result_description_font=(T.text.caption-1)*4/3
M.result_title_height=math.ceil(ui.text_line_height("IBM Plex Sans",M.result_title_font))
M.result_description_height=math.ceil(ui.text_line_height("IBM Plex Sans",M.result_description_font))
M.result_row_height=M.result_title_height+2*M.result_description_height+3+2*S.sm
M.grid_cell_width=110
M.grid_label_font=T.text.caption*4/3
M.grid_label_height=math.max(28,math.ceil(ui.text_line_height("IBM Plex Sans",M.grid_label_font)))
M.grid_row_height=math.max(76.2,7+M.grid_icon+4+M.grid_label_height)
M.grid_gap_x=6
M.grid_gap_y=5
M.quick_width=S.xl*13
M.quick_gap=S.xl
-- D11: the card's top lines up with the page title (the panel's 16 px top padding); its bottom edge is unchanged.
M.quick_top=S.md+S.xs
M.quick_height=S.huge*15-S.compact+S.xs
M.quick_padding=S.md+S.hairline/2
M.button_radius=T.radii.small+S.hairline/2
M.row_height=S.huge+S.xl
M.reason_advance=.5
M.disabled_opacity=.5
M.hover_opacity=.08
M.pressed_opacity=.12
M.quick_order={"actions.controls.dnd","actions.controls.night-light","actions.controls.stay-awake"}
M.quick_icons={
    ["actions.controls.dnd"]="notifications_off",
    ["actions.controls.night-light"]="bedtime",
    ["actions.controls.stay-awake"]="coffee",
}
-- A window's minimum (D1 section 5): narrower or shorter, the panel's scroll stage shows this much.
M.min_width,M.min_height=720,480
-- A window's header row (window-header.luau) and the panel's 15 px gap under it, which push the quick card down.
M.window=function() return ui.resolve_for_check(ui.bind("view.form"))=="window" end
M.window_header=S.huge+15
-- A window's given width, at least the minimum; docked, the spec's 1100 within 90 % of the output.
M.width=function(viewport)
    local given=Panel.given("width")
    return given and math.max(given,M.min_width) or math.min(1100,viewport*.9)
end
M.show=function(viewport,allowed) return M.width(viewport)>=T.icons.hero*30-S.xl-S.hairline and allowed~=false end
M.content_width=function(viewport,allowed)
    return M.width(viewport)-12-20-152-18-6-(M.show(viewport,allowed) and M.quick_width+M.quick_gap or 0)
end
return M
