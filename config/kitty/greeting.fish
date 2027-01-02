# Loaded after the user's Fish configuration, only in a Nacre terminal.
function fish_greeting
    command -q fastfetch; or return
    set -l config "$HOME/.config/nacre/terminal/fastfetch.jsonc"
    # Where the terminal cannot show a picture (in tmux, for example), this prints the logo as text.
    set -l text (command nacre-terminal-logo --prepare | string collect)
    if test -n "$text"
        command fastfetch --config "$config" --data-raw "$text"
    else
        command fastfetch --config "$config"
    end
end
