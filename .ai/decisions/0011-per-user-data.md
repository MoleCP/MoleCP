# 0011 Per-user data in the settings file, shared data in servers.yaml
**Status:** accepted
**Context:** The server list is shared, but colleagues need personal settings.
**Decision:** servers.yaml = shared definition (hosts, forwards with default ports, SFTP defaults). The app's settings file
(`settings.json`, macOS Application Support, Linux XDG config) = personal: selection, local port / mount / SFTP-user overrides (only values differing from the default), favorites
groups, empty departments, all settings. Keys use the server id (first alias); renames in the Servers tab migrate
selection and favorites.
**Consequences:** Renaming a server outside the app loses its personal overrides.
Key names in later ADRs (`connectServers`, `dataQueries`, …) are the keys in that file.
