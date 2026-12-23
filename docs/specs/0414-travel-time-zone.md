# N0414 — The time zone follows travel, and the weather follows the zone

- Status: Implemented; pending lead review
- Date: 2026-12-17
- Scope: owner 2026-12-16/17: "its not like correctly identifying my time zone it should do that automatically and im like not in kristiansand so it shows wrong in the weather pane".

## Behaviour

The daemon (`daemon/time_settings/auto.rs`) sets the system time zone when the owner travels.
One check runs at daemon start and again 10 s after each change of the `network` topic's
`primary_connection` (debounced). No timer, polling or retry.

1. A precise GeoClue fix (`device_location::device_zone`: no geoip, stale, inaccurate or
   zone-boundary fix) gives the zone, unless the zone was picked by hand on this network: on
   the same primary connection the hand-picked zone still wins (see Safeguards).
2. Else the network's country, only when the Privacy switch `timezoneFromCountry` is on
   (default on; off while the settings store has not loaded), no VPN carries the traffic
   (an active `vpn` topic connection, or a default route through `tun*`/`wg*`), and the zone
   was not picked by hand on this network. One request to `https://ipinfo.io/country` returns
   a country code; zone.tab must list exactly one zone for it, else nothing changes.
3. Otherwise nothing changes. A zone is applied with `SetTimezone(zone, interactive=false)`
   and only when it differs from the current one. A refusal (polkit, N0049's rule from
   `60-nacre-timezone.rules`; GeoClue's `[nacre-timezone]` entry) ends the attempt with one
   log line: no prompt, no retry.

## Safeguards

- Hand-picked zones stick. `time.set_timezone` from Settings (still interactive) stores
  `{zone, connection}` in `<state>/timezone-manual.json` (connection is the primary profile's
  NetworkManager name). While the primary connection is the same, automatic changes are
  skipped; on another network they resume. This pair is the only thing stored.
- The IP, country and coordinates are never stored or logged. The log line is
  `Automatic time zone source=<device|country|none|skipped-vpn|skipped-manual|off> zone=<resulting zone>`.
- Narrowing of N0064: Nacre still never locates the user by IP; for the time zone only, the
  IP's country is asked, under the safeguards above.

## Weather

`weather::refresh_with` compares the system zone (`/etc/localtime`) with the saved city's
zone (Open-Meteo's geocoding `timezone`, cached with the city's coordinates as `homeCity`,
`homeLatitude`, `homeLongitude`, `homeZone`). Zones compare by canonical name: the zone.tab
name, or for a tzdata backward link (Asia/Calcutta) the zone it links to (Asia/Kolkata); the
travel check and `time.set_timezone` (`changed:false`) treat an alias of the current zone the
same way. When they differ and zone.tab lists the system zone, the forecast is for the
canonical zone's city (name from its id, coordinates from zone.tab) and the topic's location
shows it; otherwise the saved city. An empty `weatherLocation`
still makes no request. Weather never uses the IP.

## Tests

`daemon/time_settings/tests.rs` (fake timedate1, fake fix, fake country fetch, zone.tab
fixture): a fix sets the zone non-interactively; TZ sets Africa/Dar_es_Salaam, US and unknown
change nothing; a VPN or tunnel default route makes no request (the fake panics); a hand-picked
zone holds on its network only and the state dir holds only the pair; switch off or unloaded
makes no request; a refusal is one non-interactive call. `weather.rs`: Dar es Salaam when the
zone differs, the saved city when it matches, no geocoding for the cached saved zone, zero
requests with no city. `device_location.rs`: single-zone country mapping.
