-- SPDX-License-Identifier: GPL-3.0-only
-- NacreCalendarCard geometry, sized to the Today summary column.
local ui=require("bead.ui")
local kit=require("bead.kit")
local function monthButton(id,icon,label,delta,left)
    return kit.IconButton{id=id,text=icon,aria_label=label,left=left,top=8,position="absolute",
        width=30,height=30,padding=0,radius=15,fill="transparent",hover_fill=ui.alpha("onSurface",.08),
        font_size=kit.tokens.icons.medium*4/3,text_align="center",on_activate=ui.action("calendar_month",delta)}
end
-- `pick`: the action a day runs with its date; the days are plain text without it. `item.selected` and `item.marked`
-- (the control centre's) ring the chosen day and put a dot under a day with events.
return function(width,height,pick)
    width,height=width or 291.4,height or 288
    local titleSize=math.min(14,math.max(11,width/40))*4/3
    local weekdaySize=10*4/3
    local daySize=titleSize
    local cellWidth=(width-24)/7
    local dayHeight=math.max(24,math.min(54,(height-92)/6))
    return ui.Box{id="calendar",width=width,height=height,
        ui.Text{id="heading",position="absolute",left=44,top=12,width=width-88,height=24,
            text=ui.bind("calendar.title"),font_size=titleSize,text_align="center"},
        monthButton("previous","chevron_left",ui.tr("bead.panel.calendar-previous"),-1,8),
        monthButton("next","chevron_right",ui.tr("bead.panel.calendar-next"),1,width-38),
        ui.Grid{id="weekdays",position="absolute",left=12,top=52,width=width-24,columns=7,row_height=28,
            ui.Repeat{id="names",model=ui.bind("calendar.weekdays"),key="id",render=function(item)
                return ui.Box{id="weekday",width=cellWidth,height=28,
                    ui.Text{id="label",position="absolute",top=5,width=cellWidth,height=18,text=item.name,
                        font_size=weekdaySize,text_align="center",color="onSurfaceVariant"}}
            end}},
        ui.Grid{id="days",position="absolute",left=12,top=80,width=width-24,columns=7,row_height=dayHeight,
            ui.Repeat{id="dates",model=ui.bind("calendar.days"),key="id",render=function(item)
                local ink=item.today and "onPrimaryVivid" or item.in_month and "onSurface" or "onSurfaceVariant"
                local parts={
                    ui.Box{id="today",position="absolute",left=math.max(0,(cellWidth-30)/2),top=math.floor((dayHeight-30)/2),width=30,height=30,
                        radius=15,fill="primaryVivid",visible=item.today},
                    item.selected and ui.Box{id="selected",position="absolute",left=math.max(0,(cellWidth-34)/2),top=math.floor((dayHeight-34)/2),width=34,height=34,
                        radius=17,fill="transparent",border_width=2,border_color="primary"} or false,
                    item.marked and ui.Box{id="mark",position="absolute",left=(cellWidth-4)/2,top=math.floor(dayHeight/2)+9,width=4,height=4,
                        radius=2,fill=item.today and "onPrimaryVivid" or "primary"} or false,
                    ui.Text{id="label",position="absolute",top=math.floor((dayHeight-20)/2),width=cellWidth,height=20,text=item.label,
                        font_size=daySize,text_align="center",color=ink}}
                local cell={id="cell",width=cellWidth,height=dayHeight}
                for _,part in ipairs(parts) do if part then cell[#cell+1]=part end end
                if not (pick and item.label~="") then return ui.Box(cell) end
                cell.padding,cell.radius,cell.fill,cell.hover_fill=0,dayHeight/2,"transparent",ui.alpha("onSurface",.08)
                cell.aria_label,cell.on_activate=item.name,ui.action(pick,item.id)
                return kit.Button(cell)
            end}},
    }
end
