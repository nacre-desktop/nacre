-- SPDX-License-Identifier: GPL-3.0-only
-- Battery summary popout, sized to the bar's battery-width body.
local ui=require("bead.ui")
local kit=require("bead.kit")
return function(options)
local embedded=options~=nil
local panel=require("./body")
local T=kit.tokens
local level=ui.resolve_for_check(ui.bind("battery.level"))
local width=embedded and options.width or ui.resolve_for_check(ui.bind("view.width"))
local percent=ui.resolve_for_check(ui.bind("status.primary"))
local known=type(percent)=="string" and string.find(percent,"%%")~=nil
local choices={}
local active=""
local degraded=""
local message=ui.resolve_for_check(ui.bind("cc.message"))
local awake
local sources=ui.resolve_for_check(ui.bind("cc.src")) or {}
for _,source in ipairs(sources) do
    if source.id=="power.profile" then choices=source.choices or {};active=source.status;degraded=source.note or "" end
    if source.id=="stay-awake.state" then awake=source end
end
local padding=embedded and 0 or T.spacing.panel
local inner=width-padding*2
-- D.1: the bar's quick dropdown adds its one-tap Stay awake switch and "Open control centre" (docked, the
-- control centre shows both itself; read-only, without the daemon, there is no control centre).
local quick,quick_height={},0
if not embedded and #sources>0 then
    if awake then
        local label=ui.tr("bead.panel.control-awake")
        local icon=T.icons.large*4/3
        table.insert(quick,ui.Row{id="awake",width=inner,height=36,gap=T.spacing.md,align="center",
            ui.Text{id="awake-icon",text="coffee",family="Material Symbols Rounded",font_size=icon,width=icon+2,height=24,shrink=0,color="onSurfaceVariant"},
            ui.Text{id="awake-label",text=label,width=inner-icon-2-46-T.spacing.md*2,height=22,shrink=0,font_size=(T.text.caption+1)*4/3,color="onSurface"},
            kit.Switch{id="awake-switch",checked=awake.on==true,aria_label=label,
                on_activate=awake.toggle and ui.action("cc.do","toggle:stay-awake.state") or nil}})
        quick_height+=36+T.spacing.sm
    end
    local node,h=require("./open-control")(inner,"battery")
    table.insert(quick,node)
    quick_height+=h+T.spacing.sm
end
return panel(embedded,{id="status-popout",edge="top",open=ui.bind("panel.open"),
    width=width,height=embedded and (72+20+T.spacing.sm) or 2*padding+180+5*T.spacing.sm+quick_height,
    padding=padding,gap=T.spacing.sm,radius=T.radii.medium,fill="surface",
    ui.Text{id="percent",visible=not embedded,text=known and ui.bind("status.primary") or "—",width=inner,height=40,
        family=T.fonts.sans,font_size=T.text.headline*4/3,text_align="center",color="onSurface"},
    ui.Box{id="track",visible=not embedded,width=inner,height=8,radius=4,fill="surfaceContainer",
        ui.Box{id="level",position="absolute",left=0,top=0,
            width=known and inner*math.max(0,math.min(100,level))/100 or 0,
            height=8,radius=4,fill="primaryVivid"}},
    ui.Text{id="estimate",visible=not embedded,text=known and ui.bind("status.secondary") or ui.bind("status.primary"),width=inner,height=20,
        font_size=(T.text.caption+1)*4/3,text_align="center",color="onSurfaceVariant"},
    ui.Text{id="profile-name",visible=not embedded,text=active~="" and active or ui.bind("status.detail"),width=inner,height=20,
        font_size=(T.text.caption+1)*4/3,text_align="center",color="onSurface"},
    ui.Row{id="profiles",width=inner,height=72,gap=T.spacing.sm,
        (function()
            local tiles={}
            for _,profile in ipairs({
                {id="power-saver",icon="eco",label="bead.osd.power-saver"},
                {id="balanced",icon="balance",label="bead.osd.balanced"},
                {id="performance",icon="bolt",label="bead.osd.performance"},
            }) do
                local choice=nil
                for _,item in ipairs(choices) do
                    if string.lower(item.name)==profile.id or item.id==profile.id then choice=item end
                end
                local selected=choice and choice.active
                local label=ui.tr(profile.label)
                local tile_width=(inner-T.spacing.sm*2)/3
                local label_size=(T.text.caption-1)*4/3
                local label_height=math.min(2,math.ceil((utf8.len(label) or #label)*label_size*.5/tile_width))*T.spacing.xl
                local icon_ink=selected and "onPrimaryContainer" or "onSurfaceVariant"
                local ink=selected and "onPrimaryContainer" or "onSurface"
                table.insert(tiles,kit.Button{id=profile.id,padding=0,
                    on_activate=choice and ui.action("cc.do","choose:power.profile:"..choice.id) or nil,width=(inner-T.spacing.sm*2)/3,height=72,
                    radius=T.radii.large,fill=selected and "primaryContainer" or "surfaceContainer",
                    ui.Column{width=(inner-T.spacing.sm*2)/3,height=72,align="center",justify="center",gap=T.spacing.xs+2,
                        ui.Text{text=profile.icon,family="Material Symbols Rounded",width=tile_width,height=24,text_align="center",font_size=T.icons.large*4/3,color=icon_ink},
                        ui.Text{text=label,width=tile_width,height=label_height,font_size=label_size,text_align="center",color=ink}}
                })
            end
            return table.unpack(tiles)
        end)()},
    ui.Text{id="profiles-status",text=message~="" and message or degraded,width=inner,height=20,
        font_size=T.text.caption*4/3,text_align="center",color="onSurfaceVariant"},
    table.unpack(quick),
})
end
