-- SPDX-License-Identifier: GPL-3.0-only
local ui = require("bead.ui")
local tone=require("./icon-tone")
local T=require("bead.kit").tokens
local Entry = ui.component("NavigationEntry", {item={id="string",name="string",icon="string",selected="boolean"}}, function(p)
    return ui.Button {
        id="entry", height=37, radius=9, padding=0, color="onSurface",
        activate_on_release=p.item.id=="widgets",
        selected=p.item.selected, fill="transparent", selected_fill=ui.tint("surface","primaryVivid",.13),
        hover_fill=ui.tint("surface","onSurface",.04), border_color="transparent",
        on_activate=p.item.id=="widgets" and ui.action("launcher.app","widgets") or ui.action("navigate",p.item.id),
        -- Enamel pearl: a rounded tab with a faint pale rim.
        ui.Box{position="absolute",left=0,top=8,width=5,height="60%",radius=2.5,fill="primaryVivid",border_width=.75,border_color=ui.alpha("onPrimaryVivid",.45),visible=p.item.selected},
        ui.Row{grow=1,gap=10,align="center",padding_left=11,
            ui.Text{text=p.item.icon,family="Material Symbols Rounded",font_size=T.icons.large,width=T.icons.large,height=28,color=p.item.selected and "primaryVivid" or tone()},
            ui.Text{text=p.item.name,font_size=14,font_weight=p.item.selected and 500 or 400,grow=1},
        },
    }
end)
return ui.component("Sidebar", {}, function(_)
    return ui.Column {id="sidebar",width=152,height="fill",gap=16,
        ui.Row{height=28,gap=9,align="center",
            ui.Image{path="ui/assets/nacre-logo.themed.svg",width=28,height=28,aria_label="Nacre"},
            ui.Text{text="Nacre",font_size=20,grow=1},
        },
        ui.Scroll{id="rail",grow=1,scroll=ui.bind("launcher.rail.scroll"),
          ui.Column{gap=3,
            ui.Repeat{id="navigation",model=ui.bind("launcher.navigation"),key="id",render=function(item)return Entry{item=item}end},
          },
        },
    }
end)
