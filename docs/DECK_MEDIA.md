# Deck media widgets (wave 4, group `deck-media`)

Feeds, actions and safety rules are listed in the header of `crates/agent/src/providers/deck_media.rs`; widget options are in
`crates/protocol/catalogue/deck-media.json`. This page is the user-facing setup guide. Windows is the main target: media
sessions, per-application volume and audio playback report "unsupported" elsewhere (Spotify and Plex work everywhere).

## Windows media sessions (no setup)

`media-sources` lists every player Windows knows (the same list as the volume flyout); tapping one makes it the player of
`media-remote`, `media-seek`, `media-modes` and `media-sleep`. A widget can pin a player instead (option `player`: the name
shown in Media sources, e.g. `Spotify`). The selection lives in the agent's memory.

## Spotify (`media-queue`, `spotify-library`, `playlists`, `media-favorites`)

RustBox has no sign-in window, so the token comes from a secret (`PUT /api/secrets` or the editor's "set value" field):

1. Create an app at <https://developer.spotify.com/dashboard> (redirect URI e.g. `http://127.0.0.1:8888/callback`).
2. Authorise it once with the scopes `user-read-playback-state user-modify-playback-state playlist-read-private user-library-read user-library-modify`
   (Authorization Code with PKCE, any helper works) and keep the **refresh token**.
3. Store the refresh token as secret `spotify_token` and the app's client id as secret `spotify_client_id` (the defaults of the
   widget options). The agent exchanges the refresh token for short-lived access tokens kept in memory only; a rotated refresh token
   replaces the stored one.
4. Without the client-id secret the token secret is used as a plain access token (valid one hour; handy for tests).

Playback commands need Spotify Premium and an active device (open Spotify on the PC first). Covers are fetched by the agent from
Spotify's image server and sent to the phone as small JPEGs.

## Plex (`plex-queue`, `plex-playlists`)

Option `url` is the server (`http://host:32400`), `token` names a secret that holds your X-Plex-Token. The token travels only in a
header to that server. `player` is the player's name (Plexamp, ...) or `auto`. The queue needs a player that answers the server's
timeline poll; tapping a track and starting a playlist use the server's `/player/playback/...` remote-control proxy.

## Soundboard and radio

`soundboard`: option `folder` is a folder on the PC; its mp3/wav/ogg/flac/m4a files become keys. Only plain file names inside that
folder play. `radio`: `stations` lines `Name|http(s)://stream`; only configured stations start. Both take `device` (a part of an output
device's name; blank = default) and `volume`. Decoding is pure Rust (symphonia), output is WASAPI shared mode.

## Sleep timer

`media-sleep` fades the player's own application volume (found by executable name) during the last 30 seconds, pauses it and puts the
volume back; cancelling restores the volume at once. The timer runs in the agent and is lost when the agent restarts.
