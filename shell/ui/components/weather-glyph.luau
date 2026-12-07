-- SPDX-License-Identifier: GPL-3.0-only
-- The Material Symbols glyph for a WMO weather code (cloud_off without one), shared by the
-- Weather page and the desktop weather widget.
return function(code)
    if type(code)~="number" or code<0 then return "cloud_off" end
    return code<=1 and "sunny" or code==2 and "partly_cloudy_day" or code==3 and "cloud"
        or (code==45 or code==48) and "foggy" or code>=95 and "thunderstorm"
        or (code>=71 and code<=77 or code==85 or code==86) and "weather_snowy" or "rainy"
end
