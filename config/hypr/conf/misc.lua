-- Nacre session behavior; host preferences may override this after base loading.
hl.config({
    misc = {
        allow_session_lock_restore = true,
        initial_workspace_tracking = 1,
        on_focus_under_fullscreen = 1,
        disable_splash_rendering = true,
        disable_hyprland_logo = true,
    },
    -- Welcome is the first-run screen: Hyprland's own update news would open over it.
    ecosystem = {
        no_update_news = true,
    },
})
