-- SPDX-License-Identifier: GPL-3.0-only
-- Isolated state contract for the input-empty drag overlay canvas.
-- The strip's visualizer bars: pixel heights computed from the 0..1 stores so Bead patches them without relayout.
-- shortcut: MAX_HALF is half the bar area at the default strip height (88), so the bars do not scale with a resized strip; upgrade if Bead gets a scaled bind.
-- Each half runs OVERLAP past the centre line (the widget anchors it there), so the two inner rounded ends hide inside each other and a band reads as one capsule; a band at 0 draws nothing.
local MAX_HALF,OVERLAP=24,4
local function spectrum_px(computed)
    for n=1,32 do computed["media.spectrum.px."..n]=function(s) local v=(s["media.spectrum."..n] or 0)*MAX_HALF return v>0 and v+OVERLAP or 0 end end
    return computed
end
return {stores={
    ["widgets.layout"]={},["widgets.draft"]={},
    ["widgets.drag.layout"]={},["widgets.drag.base"]={},["widgets.drag.original"]={},
    ["widgets.preview"]={},
    ["widgets.editing"]=false,
    ["widgets.drag.active"]=false,["widgets.drag.source"]={},["widgets.drag.destination"]="",
    ["widgets.drag.phase"]="",["widgets.drag.epoch"]=0,["widgets.drag.snap_x"]=0,["widgets.drag.snap_y"]=0,["widgets.drag.over_remove"]=false,
    ["widgets.drag.x"]=0,["widgets.drag.y"]=0,["widgets.drag.start_x"]=0,["widgets.drag.start_y"]=0,
    ["widgets.drag.width"]=1,["widgets.drag.height"]=1,["widgets.drag.grab_x"]=0,["widgets.drag.grab_y"]=0,
    ["widgets.drag.source_origin_x"]=0,["widgets.drag.source_origin_y"]=0,["widgets.drag.source_origin_valid"]=false,
    ["widgets.drag.target_origin_x"]=0,["widgets.drag.target_origin_y"]=0,
    ["widgets.drag.app_origin_x"]=0,["widgets.drag.app_origin_y"]=0,["widgets.drag.app_origin_valid"]=false,
    ["widgets.drag.app_width"]=0,["widgets.drag.app_height"]=0,
    ["widgets.drag.target_output_id"]="",
    ["view.width"]=0,["view.height"]=0,
    ["bar.height"]=50,["bar.frame"]=true,["bar.panel.open"]=false,["bar.launcher"]=false,["bar.popouts"]=false,["bar.reconnecting"]=false,
    ["bar.recording"]=false,["bar.recording.elapsed"]="",["bar.recording.shape"]="",
    ["bar.workspace.enabled"]=true,["bar.tray.enabled"]=true,["bar.window.focus.enabled"]=true,
    ["bar.workspace.origins"]={},["bar.dashboard.enabled"]=true,["bar.tray.visible"]=false,
    ["widgets.outputs"]={},["bar.collections"]={},["bar.collection.current"]="",["bar.collection.output"]="",["bar.stack.fan"]=0,
    ["bar.workspace.count"]=0,["bar.workspace.icons"]={},["bar.workspace.hints"]=true,["bar.workspace.style"]="pearls",["bar.workspace.overflow"]=true,["bar.title.handle"]=false,
    ["bar.clock.twelve"]=false,["bar.updates.count"]=0,["bar.updates.enabled"]=true,
    ["bar.notifications.count"]=0,
    ["bead.windows"]={},["bead.workspaces"]={},["bead.focused_title"]="",
    ["bead.overview.open"]=false,["bead.overview.title"]="",["bead.overview.has_window"]=false,
    ["bead.title.app_id"]="",["bead.title.app_glyph"]="desktop_windows",["bead.title.app_icon"]="",["bead.focused_app_glyph"]="desktop_windows",["bead.focused_app_icon"]="",["bar.dnd"]=false,["bar.stack.style"]="pearls",["bar.status.badges"]=true,["bar.status.percent"]=false,["bead.desktop.network.vpn"]=false,["bead.desktop.battery.plugged"]=false,["bead.desktop.bluetooth.value"]="",
    ["bead.output.name"]="",
    ["bead.desktop.audio.percent"]=0,["bead.desktop.audio.device"]="Output unavailable",
    ["bead.desktop.audio.label"]="Unavailable",["bead.desktop.titlevisible"]=true,
    ["bead.desktop.clock"]="--:--",["bead.desktop.clock.seconds"]="--:--:--",["bead.desktop.clock.date"]="",["bead.desktop.wallpaper.luma"]={},
    ["bead.desktop.audio"]="volume_mute",["bead.desktop.audio.available"]=false,
    ["bead.desktop.battery"]="battery_unknown",["bead.desktop.battery.value"]="",
    ["bead.desktop.battery.value.width"]=3,["bead.desktop.network"]="wifi_off",
    ["bead.desktop.bluetooth"]="bluetooth_disabled",["bead.desktop.tray"]={},
    ["bead.desktop.menu"]={},["bead.desktop.tray.tooltip"]="",
    ["bead.desktop.tray.tooltip.visible"]=false,
        ["launcher.apps"]={},["dashboard.host"]={},["dashboard.host.uptime"]="",["bluetooth.devices"]={},["bluetooth.power_checked"]=false,
    ["network.rows"]={},["network.wifi_enabled"]=false,["notifications.rows"]={},
    ["status.updates_checked"]="Never checked",["status.updates_can_open"]=false,["status.updates_can_refresh"]=false,
    ["session.enabled"]=false,["session.busy"]=false,["session.confirm"]="",["session.confirm_action"]="",["session.message"]="",
    -- W0 data widgets (crate::widgets::DATA_STORES; the editor and app behaviors declare the same).
    ["dashboard.state"]="unavailable",["dashboard.track"]="",["dashboard.track_detail"]="",["dashboard.artist"]="",["dashboard.album"]="",["dashboard.metric"]="",
    ["dashboard.progress"]=0,["dashboard.progress.sweep"]=0,["dashboard.can_previous"]=false,["dashboard.can_toggle"]=false,["dashboard.can_next"]=false,["dashboard.art"]=false,["dashboard.control"]=false,
    -- The strip's visualizer (crate::widgets::SPECTRUM): one number store per bar, never a list.
    ["media.spectrum.live"]=false,["media.spectrum.1"]=0,["media.spectrum.2"]=0,["media.spectrum.3"]=0,["media.spectrum.4"]=0,["media.spectrum.5"]=0,["media.spectrum.6"]=0,["media.spectrum.7"]=0,["media.spectrum.8"]=0,
    ["media.spectrum.9"]=0,["media.spectrum.10"]=0,["media.spectrum.11"]=0,["media.spectrum.12"]=0,["media.spectrum.13"]=0,["media.spectrum.14"]=0,["media.spectrum.15"]=0,["media.spectrum.16"]=0,
    ["media.spectrum.17"]=0,["media.spectrum.18"]=0,["media.spectrum.19"]=0,["media.spectrum.20"]=0,["media.spectrum.21"]=0,["media.spectrum.22"]=0,["media.spectrum.23"]=0,["media.spectrum.24"]=0,
    ["media.spectrum.25"]=0,["media.spectrum.26"]=0,["media.spectrum.27"]=0,["media.spectrum.28"]=0,["media.spectrum.29"]=0,["media.spectrum.30"]=0,["media.spectrum.31"]=0,["media.spectrum.32"]=0,
    ["dashboard.weather.ready"]=false,["dashboard.weather.stale"]=false,["dashboard.weather.heading"]="",["dashboard.weather.summary"]="",["dashboard.weather.detail"]="",["dashboard.weather.metric"]="",
    ["dashboard.weather.rows"]={},["dashboard.weather.secondary"]={},["dashboard.weather.code"]=-1,["dashboard.weather.day"]=true,["dashboard.weather.city"]="",["dashboard.weather.metrics"]={},["dashboard.weather.sun_times"]="",
    ["calendar.ready"]=false,["calendar.first_weekday"]=0,["calendar.today"]="",["calendar.initialized"]=false,["calendar.follow_today"]=false,["calendar.year"]=1970,["calendar.month"]=1,["dashboard.rows"]={},["dashboard.detail"]="",
    ["dashboard.gauges"]={},["dashboard.gauge.cpu.value"]="—",["dashboard.gauge.cpu.sweep"]=0,["dashboard.gauge.memory.value"]="—",["dashboard.gauge.memory.sweep"]=0,["dashboard.gauge.storage.value"]="—",["dashboard.gauge.storage.sweep"]=0,
    ["status.hovered"]="",["status.peek.visible"]=false,["status.peek.kind"]="",["status.panel.kind"]="",
},computed=spectrum_px({
    ["bar.clock.text"]=function(s)
        local clock=s["bead.desktop.clock"]
        local hour,minute=string.match(clock,"^(%d+):(%d%d)$")
        if not s["bar.clock.twelve"] or not hour then return clock end
        local value=tonumber(hour)
        return string.format("%d:%s %s",(value+11)%12+1,minute,value<12 and "AM" or "PM")
    end,
    ["bar.updates.text"]=function(s) return tostring(s["bar.updates.count"]) end,
    ["bar.notifications.text"]=function(s) return tostring(math.min(999,s["bar.notifications.count"])) end,
    ["bar.notifications.shown"]=function(s) return s["bar.notifications.count"]>0 end,
    ["bar.notifications.badge"]=function(s) return s["bar.notifications.count"]>999 and "999+" or tostring(s["bar.notifications.count"]) end,
    ["bar.notifications.tail"]=function(s) return 7+7.5*#tostring(math.min(999,s["bar.notifications.count"])) end,
    ["bar.notifications.detail.width"]=function(s) return 1+8*#s["bar.notifications.text"] end,
    ["bar.battery.detail.width"]=function(s) return 1+8*#s["bead.desktop.battery.value"] end,
    ["bar.title"]=function(s)
        local title=s["bead.overview.open"] and s["bead.overview.title"] or ""
        if title=="" and s["bead.overview.open"] and s["bead.overview.has_window"] then title=tr("bead.bar.active-window") end
        if title=="" then title=s["bead.focused_title"] end
        return title~="" and title or tr("bead.bar.desktop-title")
    end,
    ["bar.title.cue.visible"]=function(s) return s["bead.edge.fade"]>0 end,
    ["bar.title.cue.fade"]=function(s) return s["bead.edge.fade"] end,
    ["bar.title.cue.halo"]=function(s) return .025*s["bead.edge.dwell"]*s["bead.edge.fade"] end,
    ["bar.title.cue.body"]=function(s) return (.03+.09*s["bead.edge.dwell"])*s["bead.edge.fade"] end,
    ["bar.title.cue.border"]=function(s) return (.06+.18*s["bead.edge.dwell"])*s["bead.edge.fade"] end,
})}
