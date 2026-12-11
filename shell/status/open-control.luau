-- SPDX-License-Identifier: GPL-3.0-only
-- D.1 (owner 2026-12-11): the last row of a status button's quick dropdown. It opens the control centre on that
-- kind's tab (`control.open`; the host routes it, see status_quick.rs). The dropdown opens with its focus here, with
-- the ring hidden until a key is used (it opened from a click).
local ui=require("bead.ui")
local kit=require("bead.kit")
return function(width,kind)
    local T=kit.tokens
    local icon=T.icons.large*4/3
    local label=ui.tr("bead.panel.open-control-centre")
    local height=T.spacing.sm+41
    return ui.Column{id="open-control",width=width,height=height,gap=T.spacing.sm,
        ui.Box{id="rule",width=width,height=1,fill=ui.alpha("onSurface",.07)},
        kit.Button{id="row",width=width,height=40,padding=0,radius=T.radii.small,fill="transparent",
            hover_fill=ui.alpha("onSurface",.06),aria_label=label,on_activate=ui.action("control.open",kind),
            ui.Row{id="open-row",width=width,height=40,padding_left=T.spacing.xs,gap=T.spacing.md,align="center",
                ui.Text{id="icon",text="tune",family="Material Symbols Rounded",font_size=icon,width=icon+2,height=24,shrink=0,
                    color="onSurfaceVariant"},
                ui.Text{id="label",text=label,width=width-icon-2-T.spacing.md-T.spacing.xs,height=22,shrink=0,
                    font_size=T.text.body*4/3,font_weight=500,color="onSurface"}}}},height
end
