-- SPDX-License-Identifier: GPL-3.0-only
-- The control centre's power page: the profile picker and its status line (the degradation reason, or a failed
-- call's message).
local ui=require("bead.ui")
local kit=require("bead.kit")
return function(options)
local T=kit.tokens
local inner=options.width
local choices={}
local degraded=""
local message=ui.resolve_for_check(ui.bind("cc.message"))
for _,source in ipairs(ui.resolve_for_check(ui.bind("cc.src")) or {}) do
    if source.id=="power.profile" then choices=source.choices or {};degraded=source.note or "" end
end
local height=72+20+T.spacing.sm
return ui.Column{id="status-popout",width=inner,height=height,gap=T.spacing.sm,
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
},height
end
